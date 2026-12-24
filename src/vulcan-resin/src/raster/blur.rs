// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors

use std::iter;
use std::ops::Range;

use super::runs::{LayerRuns, RunsBuilder};

/// A step in a pixel row: from `x` the value holds until the next step or the end of the
/// row. A row with no steps is dark.
type Step = (u32, u32);

impl LayerRuns {
    /// The layer under a box filter `2 · radius + 1` pixels wide along x and along y. A box
    /// filter because its sums slide, and it is worked on the steps between runs, so cost
    /// follows the edges. Past the sides of the screen counts as dark.
    pub(super) fn blurred(&self, radius_x: u32, radius_y: u32) -> Self {
        let blurs = radius_x > 0 || radius_y > 0;
        let Some(lit) = lit_rows(self).filter(|_| blurs) else {
            return self.clone();
        };
        let (width, height) = (self.width(), self.height());
        let rows = lit.start.saturating_sub(radius_y)..(lit.end + radius_y).min(height);
        let split = rows_of(self, rows.clone());
        let mut across = Rows::with_capacity(rows.len(), split.steps.len() * 2);
        for row in 0..rows.len() {
            box_row(split.row(row), width, radius_x, &mut across.steps);
            across.close_row();
        }

        let mut out = LayerRuns::builder(width, height);
        let mut down = Down::new(radius_x, radius_y);
        for y in rows.clone() {
            let lo = y.saturating_sub(radius_y).max(rows.start) - rows.start;
            let hi = (y + radius_y + 1).min(rows.end) - rows.start;
            let window = (lo..hi).map(|row| across.row(row as usize));
            down.emit(window, width, y * width, &mut out);
        }
        out.finish()
    }
}

/// Rows of steps stored end to end, so a layer costs two allocations rather than one a row.
struct Rows {
    steps: Vec<Step>,
    ends: Vec<usize>,
}

impl Rows {
    fn with_capacity(rows: usize, steps: usize) -> Self {
        Self {
            steps: Vec::with_capacity(steps),
            ends: Vec::with_capacity(rows),
        }
    }

    fn start(&self) -> usize {
        self.ends.last().copied().unwrap_or(0)
    }

    fn row(&self, index: usize) -> &[Step] {
        let start = index.checked_sub(1).map_or(0, |before| self.ends[before]);
        &self.steps[start..self.ends[index]]
    }

    /// Ends the row being written, dropping its steps if none of them is lit.
    fn close_row(&mut self) {
        let start = self.start();
        if self.steps[start..].iter().all(|&(_, value)| value == 0) {
            self.steps.truncate(start);
        }
        self.ends.push(self.steps.len());
    }
}

/// The first and one past the last row holding a lit pixel, or `None` for a blank layer.
fn lit_rows(layer: &LayerRuns) -> Option<Range<u32>> {
    let width = layer.width();
    let mut at = 0u32;
    let (mut first, mut last) = (None, 0);
    for run in layer.runs() {
        if run.grey != 0 {
            first.get_or_insert(at / width);
            last = (at + run.length - 1) / width + 1;
        }
        at += run.length;
    }
    first.map(|first| first..last)
}

/// The rows of `range` as steps, splitting runs where they wrap from one row to the next.
fn rows_of(layer: &LayerRuns, range: Range<u32>) -> Rows {
    let width = layer.width();
    let (first, past) = (range.start * width, range.end * width);
    let mut rows = Rows::with_capacity(range.len(), layer.run_count() + range.len());
    let mut current = range.start;
    let mut at = 0u32;
    for run in layer.runs() {
        let mut x = at.max(first);
        at += run.length;
        while x < at.min(past) {
            let row = x / width;
            for _ in current..row {
                rows.close_row();
            }
            current = row;
            let start = rows.start();
            push_step(&mut rows.steps, start, x % width, u32::from(run.grey));
            x = at.min((row + 1) * width);
        }
    }
    for _ in current..range.end {
        rows.close_row();
    }
    rows
}

/// Value of a step row at pixel `x`, dark past either end.
fn value_at(steps: &[Step], width: u32, x: i64) -> u32 {
    if x < 0 || x >= i64::from(width) {
        return 0;
    }
    let index = steps.partition_point(|&(from, _)| i64::from(from) <= x);
    index.checked_sub(1).map_or(0, |i| steps[i].1)
}

/// Reads a step row at positions that mostly move forward, without searching it again.
struct Reader<'a> {
    steps: &'a [Step],
    width: u32,
    next: usize,
}

impl<'a> Reader<'a> {
    fn new(steps: &'a [Step], width: u32) -> Self {
        Self {
            steps,
            width,
            next: 0,
        }
    }

    fn at(&mut self, x: i64) -> u32 {
        if x < 0 || x >= i64::from(self.width) {
            return 0;
        }
        let behind = self
            .next
            .checked_sub(1)
            .is_some_and(|last| i64::from(self.steps[last].0) > x);
        if behind {
            self.next = 0;
        }
        while self
            .steps
            .get(self.next)
            .is_some_and(|&(from, _)| i64::from(from) <= x)
        {
            self.next += 1;
        }
        self.next.checked_sub(1).map_or(0, |i| self.steps[i].1)
    }
}

/// Appends a row's sums over `[x - radius, x + radius]`, left unscaled, to `out`. Within `radius`
/// of a step pixels are summed one at a time; other stretches are value times window.
fn box_row(steps: &[Step], width: u32, radius: u32, out: &mut Vec<Step>) {
    if steps.is_empty() {
        return;
    }
    // A window of one pixel sums to the row itself, which the merged ranges below cannot express.
    if radius == 0 {
        out.extend_from_slice(steps);
        return;
    }
    let (row, span, reach) = (out.len(), 2 * radius + 1, i64::from(radius));
    let (mut first, mut lead, mut trail) = (
        Reader::new(steps, width),
        Reader::new(steps, width),
        Reader::new(steps, width),
    );
    let mut x = 0u32;
    for (lo, hi) in near_steps(steps, width, radius) {
        if x < lo {
            push_step(out, row, x, value_at(steps, width, i64::from(x)) * span);
        }
        let (lo_x, hi_x) = (i64::from(lo), i64::from(hi));
        let mut sum: u32 = (lo_x - reach..=lo_x + reach).map(|x| first.at(x)).sum();
        for x in lo_x..hi_x {
            push_step(out, row, x as u32, sum);
            sum = sum + lead.at(x + reach + 1) - trail.at(x - reach);
        }
        x = hi;
    }
    if x < width {
        push_step(out, row, x, value_at(steps, width, i64::from(x)) * span);
    }
}

/// The pixels whose window straddles a step, as merged ranges clipped to the row.
///
/// The screen's own sides count as steps, since the window reads dark past them.
fn near_steps(steps: &[Step], width: u32, radius: u32) -> impl Iterator<Item = (u32, u32)> {
    let mut edges = steps
        .iter()
        .map(|&(from, _)| from)
        .chain(iter::once(width))
        .peekable();
    iter::from_fn(move || {
        let edge = edges.next()?;
        let (lo, mut hi) = (edge.saturating_sub(radius), (edge + radius).min(width));
        while let Some(&next) = edges.peek() {
            if next.saturating_sub(radius) > hi {
                break;
            }
            hi = hi.max((next + radius).min(width));
            edges.next();
        }
        Some((lo, hi))
    })
    .filter(|(lo, hi)| lo < hi)
}

/// Adds a step to the row that starts at `row` in `steps`, unless it repeats the last.
fn push_step(steps: &mut Vec<Step>, row: usize, x: u32, value: u32) {
    if steps[row..].last().is_none_or(|&(_, last)| last != value) {
        steps.push((x, value));
    }
}

/// The vertical pass, with its scratch kept from one row to the next.
struct Down {
    area: u32,
    edges: Vec<u32>,
}

impl Down {
    fn new(radius_x: u32, radius_y: u32) -> Self {
        Self {
            area: (2 * radius_x + 1) * (2 * radius_y + 1),
            edges: Vec::new(),
        }
    }

    /// Adds a window of row sums column by column and writes the average from `row_start`.
    fn emit<'a>(
        &mut self,
        window: impl Iterator<Item = &'a [Step]>,
        width: u32,
        row_start: u32,
        out: &mut RunsBuilder,
    ) {
        let mut readers: Vec<Reader<'a>> = window.map(|row| Reader::new(row, width)).collect();
        self.edges.clear();
        self.edges.extend(
            readers
                .iter()
                .flat_map(|row| row.steps.iter().map(|&(x, _)| x)),
        );
        self.edges.sort_unstable();
        self.edges.dedup();
        for (i, &x) in self.edges.iter().enumerate() {
            let end = self.edges.get(i + 1).copied().unwrap_or(width);
            let sum: u32 = readers.iter_mut().map(|row| row.at(i64::from(x))).sum();
            out.pad_to(row_start + x);
            out.push(end - x, ((sum + self.area / 2) / self.area) as u8);
        }
    }
}
