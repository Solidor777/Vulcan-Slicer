// SPDX-License-Identifier: GPL-3.0-only
//! The profile as text: a header, the summary tree, the slowest frames, one row per frame, the
//! name and thread tables, and every kept span.
//!
//! Fields on a line are separated by single spaces and names hold none, so a reader splits on
//! spaces. Times are printed in milliseconds with three decimals, and an exact zero as `0`; span
//! lines are in nanoseconds.

use super::Dump;
use super::aggregate::{FRAME_ROOT, Folded, FrameRow, Key, UNFRAMED_ROOT};
use crate::FORMAT_VERSION;

/// How many of the slowest frames are written out in full.
const SLOWEST_FRAMES: usize = 10;

/// The line number of the first section heading: four header lines and a blank line come first.
const FIRST_SECTION_LINE: usize = 6;

/// The facts of a session that the header states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Header {
    /// Whether the build is optimised without debug assertions.
    pub(crate) release: bool,
    /// The groups the session was asked to record; `None` for every group.
    pub(crate) groups: Option<Vec<String>>,
    /// The measured cost of one recorded scope, nanoseconds.
    pub(crate) scope_cost_ns: u64,
    /// Whether GPU time was measured: `yes`, `no` or `unavailable`.
    pub(crate) gpu_timing: &'static str,
    /// How many frames had their spans dropped to stay inside the span budget.
    pub(crate) frames_without_spans: usize,
    /// The groups the session was asked to record that no scope named.
    pub(crate) groups_not_seen: Vec<String>,
}

/// `text` as one field of a line: white space becomes `_` and an empty text is `_`, so fields
/// split on spaces and no field is missing.
pub(crate) fn field(text: &str) -> String {
    if text.is_empty() {
        return "_".to_owned();
    }
    text.chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect()
}

/// `ns` nanoseconds in milliseconds with three decimals; an exact zero is `0`.
fn ms(ns: u64) -> String {
    if ns == 0 {
        "0".to_owned()
    } else {
        format!("{:.3}", ns as f64 / 1e6)
    }
}

/// `ns` nanoseconds in milliseconds with all six decimals, so the text holds the exact value; an
/// exact zero is `0`. A frame's start is written this way: a reader places a span in a frame by
/// comparing the span's start with it.
fn exact_ms(ns: u64) -> String {
    if ns == 0 {
        "0".to_owned()
    } else {
        format!("{}.{:06}", ns / 1_000_000, ns % 1_000_000)
    }
}

/// `names` joined with commas, or `none` when there are none.
fn list(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names
            .iter()
            .map(|name| field(name))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// The dump and the folded session together, for the functions that print nodes.
struct Printer<'a> {
    /// The recorded spans and names.
    dump: &'a Dump,
    /// The tree and the frame rows.
    folded: &'a Folded,
}

impl Printer<'_> {
    /// The children of `node` in printing order: scopes in the order they first ran in; then
    /// tracks in the order of the thread table; then the not-covered line. The order does not
    /// depend on which thread named a scope first or on the order frames were folded in.
    fn children(&self, node: usize) -> Vec<usize> {
        let mut children = self.folded.nodes[node].children.clone();
        children.sort_by_key(|child| match &self.folded.nodes[*child].key {
            Key::Scope(name) => {
                let first_ns = self.folded.nodes[*child].stats.first_ns;
                (0, first_ns, format!("{name:010}"))
            }
            Key::Track(name) => {
                let at = self
                    .dump
                    .tracks
                    .iter()
                    .position(|track| track.name == *name);
                (1, at.map_or(u64::MAX, |at| at as u64), name.clone())
            }
            Key::NotCovered => (2, 0, String::new()),
            Key::Frame | Key::Unframed => (3, 0, String::new()),
        });
        children
    }

    /// The printed name of `node`.
    fn name(&self, node: usize) -> String {
        match &self.folded.nodes[node].key {
            Key::Frame => "frame".to_owned(),
            Key::Unframed => "none".to_owned(),
            Key::Track(name) => format!("[{}]", field(name)),
            Key::Scope(name) => field(&self.dump.names[*name as usize].1),
            Key::NotCovered => "[not-covered]".to_owned(),
        }
    }

    /// The group column of `node`: a scope's group, `-` for anything else.
    fn group(&self, node: usize) -> String {
        match &self.folded.nodes[node].key {
            Key::Scope(name) => field(&self.dump.names[*name as usize].0),
            _ => "-".to_owned(),
        }
    }

    /// The time `node` spent outside its children, nanoseconds: a scope's total less its child
    /// scopes; a frame's not-covered time; nothing for a track.
    fn self_ns(&self, node: usize) -> u64 {
        let nodes = &self.folded.nodes;
        let children = || nodes[node].children.iter().map(|child| &nodes[*child]);
        match &nodes[node].key {
            Key::Scope(_) => nodes[node]
                .stats
                .total_ns
                .saturating_sub(children().map(|child| child.stats.total_ns).sum()),
            Key::Frame => children()
                .filter(|child| child.key == Key::NotCovered)
                .map(|child| child.stats.total_ns)
                .sum(),
            Key::NotCovered => nodes[node].stats.total_ns,
            Key::Track(_) | Key::Unframed => 0,
        }
    }

    /// Appends the summary lines of `node` and everything below it.
    fn summary(&self, node: usize, depth: usize, lines: &mut Vec<String>) {
        let stats = &self.folded.nodes[node].stats;
        let mean = stats.total_ns.checked_div(stats.calls).unwrap_or(0);
        let worst = stats
            .worst
            .map_or("-".to_owned(), |frame| frame.to_string());
        lines.push(format!(
            "{}{} {} {} {} {} {} {} {} {worst}",
            "  ".repeat(depth),
            self.name(node),
            self.group(node),
            stats.calls,
            ms(stats.total_ns),
            ms(self.self_ns(node)),
            ms(mean),
            ms(stats.min_ns),
            ms(stats.max_ns),
        ));
        for child in self.children(node) {
            self.summary(child, depth + 1, lines);
        }
    }

    /// Appends what `node` and everything below it did in the frame of `row`.
    fn frame_tree(&self, row: &FrameRow, node: usize, depth: usize, lines: &mut Vec<String>) {
        for child in self.children(node) {
            if let Some(cell) = row.cell(child) {
                lines.push(format!(
                    "{}{} {} {}",
                    "  ".repeat(depth),
                    self.name(child),
                    cell.calls,
                    ms(cell.total_ns)
                ));
                self.frame_tree(row, child, depth + 1, lines);
            }
        }
    }

    /// Appends `node`'s descendants to `columns`, each with its path from the frame root.
    fn columns(&self, node: usize, path: &str, columns: &mut Vec<(usize, String)>) {
        for child in self.children(node) {
            let here = if path.is_empty() {
                self.name(child)
            } else {
                format!("{path}/{}", self.name(child))
            };
            columns.push((child, here.clone()));
            self.columns(child, &here, columns);
        }
    }

    /// The summary section.
    fn summary_section(&self) -> Vec<String> {
        let nodes = &self.folded.nodes;
        let mut lines = vec![
            "# summary (ms): scope group calls total self mean min max worst-frame".to_owned(),
        ];
        if nodes[FRAME_ROOT].stats.calls > 0 {
            self.summary(FRAME_ROOT, 0, &mut lines);
        }
        if !nodes[UNFRAMED_ROOT].children.is_empty() {
            self.summary(UNFRAMED_ROOT, 0, &mut lines);
        }
        lines
    }

    /// The section of the slowest frames, each written out in full.
    fn slowest_section(&self) -> Vec<String> {
        let rows = &self.folded.rows;
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by_key(|index| (std::cmp::Reverse(rows[*index].work_ns), *index));
        order.truncate(SLOWEST_FRAMES);
        let mut lines = vec![format!(
            "# slowest frames ({}): scope calls ms",
            order.len()
        )];
        for index in order {
            lines.push(format!("frame {index} {}", ms(rows[index].work_ns)));
            self.frame_tree(&rows[index], FRAME_ROOT, 1, &mut lines);
        }
        lines
    }

    /// The section with one row per frame and one column per node below the frame root.
    fn frames_section(&self) -> Vec<String> {
        let mut columns = Vec::new();
        self.columns(FRAME_ROOT, "", &mut columns);
        let paths: Vec<&str> = columns.iter().map(|(_, path)| path.as_str()).collect();
        let mut lines = vec![
            "# frames (ms): frame start work wait, then the columns".to_owned(),
            format!("# columns: {}", paths.join(" ")),
        ];
        for (index, row) in self.folded.rows.iter().enumerate() {
            let mut line = format!(
                "{index} {} {} {}",
                exact_ms(row.start_ns.saturating_sub(self.dump.started_ns)),
                ms(row.work_ns),
                ms(row.wait_ns)
            );
            for (node, _) in &columns {
                line.push(' ');
                line.push_str(&ms(row.cell(*node).map_or(0, |cell| cell.total_ns)));
            }
            lines.push(line);
        }
        lines
    }

    /// The name table, the thread table and the span lines.
    fn tables(&self) -> [Vec<String>; 3] {
        let mut names = vec!["# names: id group name".to_owned()];
        for (id, (group, name)) in self.dump.names.iter().enumerate() {
            names.push(format!("{id} {} {}", field(group), field(name)));
        }
        let mut threads = vec!["# threads: id name".to_owned()];
        let mut spans =
            vec!["# spans: thread name depth start-delta-ns length-ns [sender]".to_owned()];
        for (id, track) in self.dump.tracks.iter().enumerate() {
            threads.push(format!("{id} {}", field(&track.name)));
            let mut last = self.dump.started_ns;
            for span in &track.spans {
                let delta = span.start_ns.saturating_sub(last);
                last = span.start_ns;
                spans.push(format!(
                    "{id} {} {} {delta} {}",
                    span.name, span.depth, span.len_ns
                ));
            }
        }
        [names, threads, spans]
    }
}

/// The profile as text.
pub(crate) fn render(dump: &Dump, folded: &Folded, header: &Header) -> String {
    let printer = Printer { dump, folded };
    let [names, threads, spans] = printer.tables();
    let sections = [
        ("summary", printer.summary_section()),
        ("slowest", printer.slowest_section()),
        ("frames", printer.frames_section()),
        ("names", names),
        ("threads", threads),
        ("spans", spans),
    ];
    let mut line = FIRST_SECTION_LINE;
    let mut places = Vec::new();
    for (name, lines) in &sections {
        places.push(format!("{name} {line}"));
        line += lines.len() + 1;
    }
    let build = if header.release { "release" } else { "debug" };
    let groups = header.groups.as_deref().map_or("all".to_owned(), list);
    let mut text = format!(
        "# vulcan profile {FORMAT_VERSION}\n# build {build}; groups {groups}; scope cost {} ns; gpu timing {}\n# frames {}; frames without spans {}; groups not seen {}\n# sections: {}\n",
        header.scope_cost_ns,
        header.gpu_timing,
        folded.rows.len(),
        header.frames_without_spans,
        list(&header.groups_not_seen),
        places.join("; "),
    );
    for (_, lines) in &sections {
        text.push('\n');
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests;
