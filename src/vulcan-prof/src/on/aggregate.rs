// SPDX-License-Identifier: GPL-3.0-only
//! Folds spans into per-frame totals: the tree of scopes with its statistics, and one row per
//! frame.
//!
//! A span belongs to the frame in which its top-level ancestor starts, so the whole of a top-level
//! scope is counted in one frame even when it runs past the next frame mark. Folding is additive:
//! frames may be folded in any order, and spans of the other tracks may be added to a frame at any
//! time; only the frame thread's spans of a frame are folded once.

use std::ops::Range;

use super::Span;

/// The index of the node every frame hangs under.
pub(crate) const FRAME_ROOT: usize = 0;

/// The index of the node that holds spans outside every frame.
pub(crate) const UNFRAMED_ROOT: usize = 1;

/// What owns a run of spans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    /// The frame of this index.
    Frame(usize),
    /// No frame: the spans start before the first frame mark, or there are no marks.
    Unframed,
    /// Nothing yet: the spans' top-level ancestor is not among the spans (it is still open).
    Orphan,
}

/// A run of consecutive spans of one track with one owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Run {
    /// What the spans belong to.
    pub(crate) owner: Owner,
    /// Where the spans are in the track.
    pub(crate) range: Range<usize>,
}

/// Splits `spans` (one track, sorted by start and then depth) into runs by owner. `frames` holds
/// the start of every frame, nanoseconds, ascending.
pub(crate) fn runs(spans: &[Span], frames: &[u64]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    // The end of the top-level span the following deeper spans may belong to, nanoseconds.
    let mut root_end = None;
    for (at, span) in spans.iter().enumerate() {
        let owner = if span.depth == 0 {
            root_end = Some(span.start_ns + span.len_ns);
            match frames.partition_point(|start| *start <= span.start_ns) {
                0 => Owner::Unframed,
                after => Owner::Frame(after - 1),
            }
        } else if root_end.is_some_and(|end| {
            // A span of no length can start where its ancestor ends.
            span.start_ns < end || (span.start_ns == end && span.len_ns == 0)
        }) {
            runs.last().map_or(Owner::Orphan, |run| run.owner)
        } else {
            root_end = None;
            Owner::Orphan
        };
        match runs.last_mut() {
            Some(run) if run.owner == owner => run.range.end = at + 1,
            _ => runs.push(Run {
                owner,
                range: at..at + 1,
            }),
        }
    }
    runs
}

/// How long the frame that starts at `start_ns` worked: from its start to the end of the last
/// top-level span among `spans`, the frame thread's spans of that frame. Nanoseconds.
pub(crate) fn work_ns(spans: &[Span], start_ns: u64) -> u64 {
    spans
        .iter()
        .filter(|span| span.depth == 0)
        .map(|span| span.start_ns + span.len_ns)
        .max()
        .map_or(0, |end| end.saturating_sub(start_ns))
}

/// The time span of one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameWindow {
    /// The frame's index.
    pub(crate) index: usize,
    /// When the frame starts, nanoseconds.
    pub(crate) start_ns: u64,
    /// When the next frame starts, or the session ends for the last frame, nanoseconds.
    pub(crate) next_ns: u64,
}

/// What a node of the tree stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Key {
    /// The root of every frame.
    Frame,
    /// The root of the spans outside every frame.
    Unframed,
    /// A thread other than the frame thread, or a named track.
    Track(String),
    /// A scope, by its name id.
    Scope(u32),
    /// The part of a frame's work that no top-level scope of the frame thread covers.
    NotCovered,
}

/// The statistics of one node over the whole session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Stats {
    /// How many times the node ran.
    pub(crate) calls: u64,
    /// The sum of its runs, nanoseconds.
    pub(crate) total_ns: u64,
    /// Its shortest run, nanoseconds.
    pub(crate) min_ns: u64,
    /// Its longest run, nanoseconds.
    pub(crate) max_ns: u64,
    /// The frame that holds its longest run, when that run is in a frame.
    pub(crate) worst: Option<usize>,
    /// When its first run started, nanoseconds. Siblings are listed in this order.
    pub(crate) first_ns: u64,
}

impl Stats {
    /// Adds one run of `len_ns` nanoseconds that started at `start_ns`, in `frame`.
    fn add(&mut self, start_ns: u64, len_ns: u64, frame: Option<usize>) {
        if self.calls == 0 || start_ns < self.first_ns {
            self.first_ns = start_ns;
        }
        // Of two equally long runs the one in the earlier frame is the worst, so the result does
        // not depend on the order frames are folded in.
        let earlier = len_ns == self.max_ns && frame.is_some() && frame < self.worst;
        if self.calls == 0 || len_ns > self.max_ns || earlier {
            self.max_ns = len_ns;
            self.worst = frame;
        }
        if self.calls == 0 || len_ns < self.min_ns {
            self.min_ns = len_ns;
        }
        self.calls += 1;
        self.total_ns = self.total_ns.saturating_add(len_ns);
    }
}

/// One node of the tree: a scope under its parent scope, a track, or one of the two roots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    /// What the node stands for.
    pub(crate) key: Key,
    /// The node's children, in the order they were first seen.
    pub(crate) children: Vec<usize>,
    /// The node's statistics.
    pub(crate) stats: Stats,
}

/// What one node did in one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cell {
    /// The node's index.
    pub(crate) node: usize,
    /// How many times it ran in the frame.
    pub(crate) calls: u64,
    /// The sum of those runs, nanoseconds.
    pub(crate) total_ns: u64,
}

/// One frame's totals.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct FrameRow {
    /// When the frame starts, nanoseconds.
    pub(crate) start_ns: u64,
    /// How long the frame worked, nanoseconds.
    pub(crate) work_ns: u64,
    /// How long it then waited for the next frame, nanoseconds.
    pub(crate) wait_ns: u64,
    /// What every node that ran did in the frame, sorted by node index.
    pub(crate) cells: Vec<Cell>,
}

impl FrameRow {
    /// What the node of index `node` did in the frame, if it ran.
    pub(crate) fn cell(&self, node: usize) -> Option<&Cell> {
        self.cells
            .binary_search_by_key(&node, |cell| cell.node)
            .ok()
            .map(|at| &self.cells[at])
    }
}

/// The folded session: the tree and one row per frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folded {
    /// The nodes; `FRAME_ROOT` and `UNFRAMED_ROOT` are the roots.
    pub(crate) nodes: Vec<Node>,
    /// The frames, by index.
    pub(crate) rows: Vec<FrameRow>,
}

/// Folds frames one at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Aggregator {
    /// The nodes so far.
    nodes: Vec<Node>,
    /// The frames folded so far, by index; a frame not folded yet is an empty row.
    rows: Vec<FrameRow>,
}

impl Aggregator {
    /// An aggregator with the two roots and no frames.
    pub(crate) fn new() -> Aggregator {
        let root = |key| Node {
            key,
            children: Vec::new(),
            stats: Stats::default(),
        };
        Aggregator {
            nodes: vec![root(Key::Frame), root(Key::Unframed)],
            rows: Vec::new(),
        }
    }

    /// The child of `parent` that stands for `key`, made when missing.
    fn child(&mut self, parent: usize, key: Key) -> usize {
        let found = self.nodes[parent]
            .children
            .iter()
            .copied()
            .find(|child| self.nodes[*child].key == key);
        if let Some(found) = found {
            return found;
        }
        let made = self.nodes.len();
        self.nodes.push(Node {
            key,
            children: Vec::new(),
            stats: Stats::default(),
        });
        self.nodes[parent].children.push(made);
        made
    }

    /// Adds one run to `node`, in the session statistics and, for a run of a frame, in that
    /// frame's `cells`: `run` is its start and its length, nanoseconds.
    fn count(
        &mut self,
        node: usize,
        run: (u64, u64),
        frame: Option<usize>,
        cells: Option<&mut Vec<Cell>>,
    ) {
        let (start_ns, len_ns) = run;
        self.nodes[node].stats.add(start_ns, len_ns, frame);
        let Some(cells) = cells else {
            return;
        };
        match cells.iter_mut().find(|cell| cell.node == node) {
            Some(cell) => {
                cell.calls += 1;
                cell.total_ns = cell.total_ns.saturating_add(len_ns);
            }
            None => cells.push(Cell {
                node,
                calls: 1,
                total_ns: len_ns,
            }),
        }
    }

    /// Folds `spans` (whole top-level trees of one track, sorted by start and then depth) under
    /// `parent`. Every top-level span also counts as one run of each node in `roots`. Returns the
    /// summed length of the top-level spans, nanoseconds. `cells` gathers the runs of a frame.
    fn fold_track(
        &mut self,
        parent: usize,
        roots: &[usize],
        spans: &[Span],
        frame: Option<usize>,
        mut cells: Option<&mut Vec<Cell>>,
    ) -> u64 {
        let mut covered_ns = 0_u64;
        // The node of the open span at each depth.
        let mut open: Vec<usize> = Vec::new();
        for span in spans {
            open.truncate(usize::from(span.depth));
            let above = open.last().copied().unwrap_or(parent);
            let node = self.child(above, Key::Scope(span.name));
            let run = (span.start_ns, span.len_ns);
            self.count(node, run, frame, cells.as_deref_mut());
            if open.is_empty() {
                covered_ns = covered_ns.saturating_add(span.len_ns);
                for root in roots {
                    self.count(*root, run, frame, cells.as_deref_mut());
                }
            }
            open.push(node);
        }
        covered_ns
    }

    /// Adds `cells` to the row of the frame of `index`, making the row when missing.
    fn add_cells(&mut self, index: usize, cells: Vec<Cell>) {
        if self.rows.len() <= index {
            self.rows.resize(index + 1, FrameRow::default());
        }
        let row = &mut self.rows[index].cells;
        for cell in cells {
            match row.binary_search_by_key(&cell.node, |held| held.node) {
                Ok(at) => {
                    row[at].calls += cell.calls;
                    row[at].total_ns = row[at].total_ns.saturating_add(cell.total_ns);
                }
                Err(at) => row.insert(at, cell),
            }
        }
    }

    /// Folds the frame thread's part of one frame: `spans` are its spans of the frame. Called
    /// once for each frame.
    pub(crate) fn ingest_frame(&mut self, window: FrameWindow, spans: &[Span]) {
        let frame = Some(window.index);
        let mut cells = Vec::new();
        let work_ns = work_ns(spans, window.start_ns);
        let covered_ns = self.fold_track(FRAME_ROOT, &[], spans, frame, Some(&mut cells));
        let not_covered = self.child(FRAME_ROOT, Key::NotCovered);
        let idle = (window.start_ns, work_ns.saturating_sub(covered_ns));
        self.count(not_covered, idle, frame, Some(&mut cells));
        self.nodes[FRAME_ROOT]
            .stats
            .add(window.start_ns, work_ns, frame);
        self.add_cells(window.index, cells);
        let row = &mut self.rows[window.index];
        row.start_ns = window.start_ns;
        row.work_ns = work_ns;
        row.wait_ns = window
            .next_ns
            .saturating_sub(window.start_ns)
            .saturating_sub(work_ns);
    }

    /// Adds spans of tracks other than the frame thread, by track name, to the frame of `index`.
    pub(crate) fn ingest_others(&mut self, index: usize, tracks: &[(&str, &[Span])]) {
        let mut cells = Vec::new();
        for (name, spans) in tracks {
            let track = self.child(FRAME_ROOT, Key::Track((*name).to_owned()));
            self.fold_track(track, &[track], spans, Some(index), Some(&mut cells));
        }
        self.add_cells(index, cells);
    }

    /// Folds spans that belong to no frame, by track name.
    pub(crate) fn ingest_unframed(&mut self, tracks: &[(&str, &[Span])]) {
        for (name, spans) in tracks {
            let track = self.child(UNFRAMED_ROOT, Key::Track((*name).to_owned()));
            self.fold_track(track, &[track, UNFRAMED_ROOT], spans, None, None);
        }
    }

    /// The totals of the frame of `index`, when the frame has been folded.
    pub(crate) fn row(&self, index: usize) -> Option<&FrameRow> {
        self.rows.get(index)
    }

    /// The folded session, with a row for each of `frames` frames.
    pub(crate) fn finish(mut self, frames: usize) -> Folded {
        self.rows.resize(frames, FrameRow::default());
        Folded {
            nodes: self.nodes,
            rows: self.rows,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
