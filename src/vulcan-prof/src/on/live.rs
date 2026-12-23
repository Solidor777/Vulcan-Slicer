// SPDX-License-Identifier: AGPL-3.0-only
//! What the running session holds of the latest frames, for display while it runs.

use std::collections::HashMap;

use super::{STATE, State, THREADS, lock};

/// The most finished frames a [`LiveProfile`] holds.
const FRAMES: usize = 240;

/// The most scopes a [`LiveProfile`] lists.
const SCOPES: usize = 20;

/// One finished frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LiveFrame {
    /// From the frame's start to the end of its last top-level scope on the frame thread,
    /// nanoseconds.
    pub work_ns: u64,
    /// The rest of the time up to the next frame, nanoseconds.
    pub wait_ns: u64,
}

/// One scope over the latest frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveScope {
    /// The scope's group.
    pub group: &'static str,
    /// The scope's name.
    pub name: &'static str,
    /// How many times it ran.
    pub calls: u64,
    /// The sum of its runs, nanoseconds.
    pub total_ns: u64,
    /// Its longest run, nanoseconds.
    pub max_ns: u64,
}

/// The latest frames of the running session and the scopes that ran in them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveProfile {
    /// Whether a session runs. The other fields are empty while none does.
    pub recording: bool,
    /// The latest finished frames, oldest first.
    pub frames: Vec<LiveFrame>,
    /// The scopes that closed since the oldest of those frames started (since the session
    /// started when no frame has finished), the one with the longest run first.
    pub slowest: Vec<LiveScope>,
}

/// Reads the running session. It copies no span buffer, but it looks at every kept span and holds
/// the recorder's locks while it does, so a display reads it a few times a second, not more.
pub fn live() -> LiveProfile {
    lock(&STATE).as_ref().map(State::live).unwrap_or_default()
}

impl State {
    fn live(&self) -> LiveProfile {
        let finished = self.frames.len().saturating_sub(1);
        let first = finished.saturating_sub(FRAMES);
        let since_ns = if finished == 0 {
            self.started_ns
        } else {
            self.frames[first]
        };
        // The end of the last top-level span of each of the frames, on the frame thread.
        let mut ends = vec![0_u64; finished - first];
        let mut scopes: HashMap<u32, LiveScope> = HashMap::new();
        let mut add = |name: u32, len_ns: u64| {
            let scope = scopes.entry(name).or_insert_with(|| {
                let (group, name) = self.names[name as usize];
                LiveScope {
                    group,
                    name,
                    calls: 0,
                    total_ns: 0,
                    max_ns: 0,
                }
            });
            scope.calls += 1;
            scope.total_ns = scope.total_ns.saturating_add(len_ns);
            scope.max_ns = scope.max_ns.max(len_ns);
        };
        for thread in lock(&THREADS).iter() {
            let marks_frames = self
                .frame_thread
                .as_ref()
                .is_some_and(|marker| std::sync::Arc::ptr_eq(marker, thread));
            for span in lock(&thread.spans).iter() {
                let end_ns = span.start_ns.saturating_add(span.len_ns);
                if end_ns < since_ns {
                    continue;
                }
                add(span.name, span.len_ns);
                if marks_frames && span.depth == 0 {
                    let after = self.frames.partition_point(|start| *start <= span.start_ns);
                    if let Some(end) = after.checked_sub(first + 1).and_then(|at| ends.get_mut(at))
                    {
                        *end = (*end).max(end_ns);
                    }
                }
            }
        }
        for (_, spans) in &self.tracks {
            for span in spans {
                if span.start_ns.saturating_add(span.len_ns) >= since_ns {
                    add(span.name, span.len_ns);
                }
            }
        }
        let frames = ends
            .into_iter()
            .zip(first..)
            .map(|(end_ns, index)| {
                let start_ns = self.frames[index];
                // A frame whose spans were dropped to stay inside the budget keeps its totals.
                let work_ns = match self.aggregator.row(index) {
                    Some(row) if self.dropped[index] => row.work_ns,
                    _ => end_ns.saturating_sub(start_ns),
                };
                let length_ns = self.frames[index + 1].saturating_sub(start_ns);
                LiveFrame {
                    work_ns,
                    wait_ns: length_ns.saturating_sub(work_ns),
                }
            })
            .collect();
        let mut slowest: Vec<LiveScope> = scopes.into_values().collect();
        slowest.sort_by(|a, b| {
            b.max_ns
                .cmp(&a.max_ns)
                .then_with(|| (a.group, a.name).cmp(&(b.group, b.name)))
        });
        slowest.truncate(SCOPES);
        LiveProfile {
            recording: true,
            frames,
            slowest,
        }
    }
}
