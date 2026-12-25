// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! An area of one layer as cells of a square grid, and the operations on such areas.

use glam::Vec2;
use vulcan_geom::outlines::Outlines;

/// Row counts are held as `i32` so that a row index and a cell index are the same kind
/// of number. A grid that large cannot be built out of a build plate in the first place.
fn rows_of(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// A half-open stretch of cells `[x0, x1)` on one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub x0: i32,
    pub x1: i32,
}

impl Span {
    pub(super) fn len(self) -> i32 {
        self.x1 - self.x0
    }

    /// Whether the two touch, corner to corner included: what makes a diagonal chain of
    /// cells one piece rather than several.
    fn adjacent(self, other: Self) -> bool {
        self.x0 <= other.x1 && other.x0 <= self.x1
    }
}

/// The grid a layer is read on: square cells anchored to whole multiples of the cell size from
/// the plate origin, so a model moved a whole number of cells reads the same.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Grid {
    /// The side of a cell, millimetres.
    pub pitch_mm: f32,
}

impl Grid {
    /// Cells a distance in millimetres spans, rounded up: growing by a whole cell too
    /// many is safer than by one too few.
    pub fn cells_of(&self, distance_mm: f32) -> i32 {
        (distance_mm / self.pitch_mm).ceil().max(0.0) as i32
    }

    /// Millimetres a count of cells covers.
    pub fn millimetres_of(&self, cells: i32) -> f32 {
        cells as f32 * self.pitch_mm
    }

    /// The area of `cells` cells, mm2.
    pub fn area_mm2(&self, cells: u64) -> f32 {
        cells as f32 * self.pitch_mm * self.pitch_mm
    }

    /// The middle of a cell, in plate millimetres.
    pub fn centre_mm(&self, x: i32, y: i32) -> Vec2 {
        Vec2::new(
            (x as f32 + 0.5) * self.pitch_mm,
            (y as f32 + 0.5) * self.pitch_mm,
        )
    }

    /// The cell a point falls in.
    pub fn cell_of(&self, point: Vec2) -> [i32; 2] {
        [
            (point.x / self.pitch_mm).floor() as i32,
            (point.y / self.pitch_mm).floor() as i32,
        ]
    }
}

/// An area of one layer as run-length spans of cells, bottom row first, `starts` saying where
/// each row begins; one buffer, not a vector per row, so that a layer of a few thousand rows costs
/// two allocations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Field {
    /// Row the first entry of `starts` stands for, counted from the plate's origin.
    y0: i32,
    /// One entry per row plus one: row `index` holds `spans[starts[index]..starts[index + 1]]`.
    /// Empty while the field is.
    pub(super) starts: Vec<u32>,
    pub(super) spans: Vec<Span>,
}

impl Field {
    /// The cells of `grid` whose middle the outlines wind round more than zero times, which is
    /// the rule by which a layer picture lights a pixel.
    ///
    /// Source: the scanline fill of Foley, van Dam, Feiner and Hughes, "Computer Graphics:
    /// Principles and Practice", 1990, chapter 3, over the winding number. Chosen because it
    /// gives spans directly and its cost follows the outline, not the area.
    pub fn of_outlines(outlines: &Outlines, grid: &Grid) -> Self {
        // Each place where an edge crosses the middle line of a row, and which way it runs.
        let mut crossings: Vec<(i32, f32, i32)> = Vec::new();
        let mut start = 0;
        for &end in &outlines.ring_ends {
            let ring = &outlines.points[start..end as usize];
            start = end as usize;
            for (index, &from) in ring.iter().enumerate() {
                let from = from / grid.pitch_mm;
                let to = ring[(index + 1) % ring.len()] / grid.pitch_mm;
                // With the solid on its left a ring counts positive along a row.
                let (low, high, direction) = if to.y > from.y {
                    (from, to, -1)
                } else {
                    (to, from, 1)
                };
                // A row is crossed where its middle lies in [low, high), so a corner that two
                // edges share is crossed once.
                let rows = (low.y - 0.5).ceil() as i32..(high.y - 0.5).ceil() as i32;
                let slope = (high.x - low.x) / (high.y - low.y);
                crossings.extend(rows.map(|row| {
                    let x = (row as f32 + 0.5 - low.y).mul_add(slope, low.x);
                    (row, x, direction)
                }));
            }
        }
        crossings.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));

        let mut found: Vec<(i32, Span)> = Vec::new();
        let (mut winding, mut from) = (0, 0.0);
        for (row, x, direction) in crossings {
            if winding <= 0 {
                from = x;
            }
            let was_solid = winding > 0;
            winding += direction;
            if !was_solid || winding > 0 {
                continue;
            }
            let span = Span {
                x0: (from - 0.5).ceil() as i32,
                x1: (x - 0.5).ceil() as i32,
            };
            if span.x0 >= span.x1 {
                continue;
            }
            match found.last_mut() {
                Some((last, before)) if *last == row && before.x1 >= span.x0 => {
                    before.x1 = before.x1.max(span.x1);
                }
                _ => found.push((row, span)),
            }
        }
        Self::of_spans(found)
    }

    /// The cells of a grid `factor` times as coarse whose middle this field covers; `factor` is
    /// odd, so that such a middle is the middle of a cell of this field.
    pub fn coarsened(&self, factor: i32) -> Self {
        let half = factor / 2;
        // The first coarse cell whose middle is at or past `cell`.
        let from = |cell: i32| (cell - half + factor - 1).div_euclid(factor);
        let spans = self.rows().filter(|(y, _)| y.rem_euclid(factor) == half);
        let mut found: Vec<(i32, Span)> = Vec::new();
        for (y, row) in spans {
            let y = y.div_euclid(factor);
            for span in row {
                let coarse = Span {
                    x0: from(span.x0),
                    x1: from(span.x1),
                };
                if coarse.x0 >= coarse.x1 {
                    continue;
                }
                match found.last_mut() {
                    Some((last, before)) if *last == y && before.x1 >= coarse.x0 => {
                        before.x1 = coarse.x1;
                    }
                    _ => found.push((y, coarse)),
                }
            }
        }
        Self::of_spans(found)
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Rows this field holds anything on, bottom first, with their own index.
    pub fn rows(&self) -> impl Iterator<Item = (i32, &[Span])> {
        self.starts
            .windows(2)
            .enumerate()
            .map(move |(index, edges)| {
                (
                    self.y0 + rows_of(index),
                    &self.spans[edges[0] as usize..edges[1] as usize],
                )
            })
    }

    fn row(&self, y: i32) -> &[Span] {
        let Ok(index) = usize::try_from(y - self.y0) else {
            return &[];
        };
        match (self.starts.get(index), self.starts.get(index + 1)) {
            (Some(&from), Some(&to)) => &self.spans[from as usize..to as usize],
            _ => &[],
        }
    }

    /// Cells this field covers.
    pub fn cell_count(&self) -> u64 {
        self.spans.iter().map(|span| span.len().max(0) as u64).sum()
    }

    /// Whether a cell is covered.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.row(y).iter().any(|span| span.x0 <= x && x < span.x1)
    }

    /// The lowest and highest row, and the leftmost and rightmost cell.
    pub fn bounds(&self) -> Option<([i32; 2], [i32; 2])> {
        if self.is_empty() {
            return None;
        }
        let low = self.spans.iter().map(|span| span.x0).min()?;
        let high = self.spans.iter().map(|span| span.x1).max()? - 1;
        let last = self.y0 + rows_of(self.starts.len().saturating_sub(2));
        Some(([low, self.y0], [high, last]))
    }

    /// What this field covers and `other` does not.
    pub fn without(&self, other: &Self) -> Self {
        let mut rows = Rows::default();
        let mut left = Vec::new();
        for (y, spans) in self.rows() {
            left.clear();
            subtract_widened(spans, other.row(y), 0, &mut left);
            rows.push(y, &left);
        }
        rows.finish()
    }

    /// Whether any cell of this field sits next to a cell of `other`, corners included.
    pub fn adjoins(&self, other: &Self) -> bool {
        self.rows()
            .any(|(y, spans)| (-1..=1).any(|dy| neighbouring(spans, other.row(y + dy))))
    }

    /// What this field covers that `other` does not reach within `radius` cells, equal to
    /// `self.without(&other.grown(radius))` without building the grown field; the hottest sweep.
    pub fn uncarried_by(&self, other: &Self, radius: i32) -> Self {
        if radius <= 0 {
            return self.without(other);
        }

        let reach = disc_reach(radius);
        let mut rows = Rows::default();
        let (mut left, mut kept) = (Vec::new(), Vec::new());
        for (y, spans) in self.rows() {
            left.clear();
            subtract_widened(spans, other.row(y), reach[0], &mut left);
            for dy in 1..=radius {
                let widen = reach[dy as usize];
                for step in [dy, -dy] {
                    if left.is_empty() {
                        break;
                    }
                    kept.clear();
                    subtract_widened(&left, other.row(y + step), widen, &mut kept);
                    std::mem::swap(&mut left, &mut kept);
                }
            }
            rows.push(y, &left);
        }
        rows.finish()
    }

    /// This field pulled back from its own edge by `radius` cells: what is left after a
    /// disc of that size can no longer be put down inside it.
    pub fn shrunk(&self, radius: i32) -> Self {
        if radius <= 0 || self.is_empty() {
            return self.clone();
        }

        let reach = disc_reach(radius);
        let mut rows = Rows::default();
        let (mut kept, mut narrow, mut both) = (Vec::new(), Vec::new(), Vec::new());
        for (y, spans) in self.rows() {
            kept.clear();
            narrowed(spans, reach[0], &mut kept);
            for dy in 1..=radius {
                let widen = reach[dy as usize];
                for step in [dy, -dy] {
                    if kept.is_empty() {
                        break;
                    }
                    narrow.clear();
                    narrowed(self.row(y + step), widen, &mut narrow);
                    both.clear();
                    intersect(&kept, &narrow, &mut both);
                    std::mem::swap(&mut kept, &mut both);
                }
            }
            rows.push(y, &kept);
        }
        rows.finish()
    }

    /// The outline of this field, one cell thick. Where a part peels off the film first,
    /// and where a lattice of supports leaves the widest gap.
    pub fn rim(&self) -> Self {
        self.without(&self.shrunk(1))
    }

    /// Everything either field covers.
    pub fn with(&self, other: &Self) -> Self {
        if self.is_empty() {
            return other.clone();
        }
        if other.is_empty() {
            return self.clone();
        }

        let first = self.y0.min(other.y0);
        let last =
            (self.y0 + rows_of(self.starts.len())).max(other.y0 + rows_of(other.starts.len()));
        let mut rows = Rows::default();
        let mut row: Vec<Span> = Vec::new();
        for y in first..=last {
            row.clear();
            row.extend_from_slice(self.row(y));
            row.extend_from_slice(other.row(y));
            merge(&mut row);
            rows.push(y, &row);
        }
        rows.finish()
    }

    /// A field built from its spans, which arrive row by row from the bottom.
    pub(super) fn of_spans(spans: Vec<(i32, Span)>) -> Self {
        let mut rows = Rows::default();
        let mut row: Vec<Span> = Vec::new();
        let mut y = spans.first().map_or(0, |&(y, _)| y);
        for (at, span) in spans {
            if at != y {
                rows.push(y, &row);
                row.clear();
                y = at;
            }
            row.push(span);
        }
        rows.push(y, &row);
        rows.finish()
    }
}

/// Collects a field one row at a time, bottom first; empty leading rows are dropped and gaps
/// filled, so equal cells compare equal.
#[derive(Debug, Default)]
struct Rows {
    y0: i32,
    starts: Vec<u32>,
    spans: Vec<Span>,
}

impl Rows {
    /// Adds row `y`, whose spans must be sorted and disjoint. Rows must arrive in
    /// increasing order of `y`.
    fn push(&mut self, y: i32, spans: &[Span]) {
        if spans.is_empty() {
            return;
        }
        if self.starts.is_empty() {
            self.y0 = y;
            self.starts.push(0);
        }

        let next = self.y0 + rows_of(self.starts.len() - 1);
        debug_assert!(y >= next, "rows arrive bottom first");
        for _ in next..y {
            self.starts.push(self.spans.len() as u32);
        }
        self.spans.extend_from_slice(spans);
        self.starts.push(self.spans.len() as u32);
    }

    fn finish(self) -> Field {
        Field {
            y0: self.y0,
            starts: self.starts,
            spans: self.spans,
        }
    }
}

/// Sorts a row's spans and welds the ones that touch, so every row stays a disjoint list
/// in increasing order.
fn merge(spans: &mut Vec<Span>) {
    if spans.len() > 1 {
        spans.sort_unstable_by_key(|span| span.x0);
    }
    let mut kept = 0;
    for index in 1..spans.len() {
        let span = spans[index];
        if span.x0 <= spans[kept].x1 {
            spans[kept].x1 = spans[kept].x1.max(span.x1);
        } else {
            kept += 1;
            spans[kept] = span;
        }
    }
    spans.truncate(spans.len().min(kept + 1));
}

/// Writes into `left` the parts of `spans` that `cut` leaves once its spans are pushed out by
/// `widen` cells; applied as read, since the widened row is discarded at once.
fn subtract_widened(spans: &[Span], cut: &[Span], widen: i32, left: &mut Vec<Span>) {
    if cut.is_empty() {
        left.extend_from_slice(spans);
        return;
    }
    for span in spans {
        let mut x = span.x0;
        for hole in cut {
            let (low, high) = (hole.x0 - widen, hole.x1 + widen);
            if high <= x {
                continue;
            }
            if low >= span.x1 {
                break;
            }
            if low > x {
                left.push(Span { x0: x, x1: low });
            }
            x = x.max(high);
            if x >= span.x1 {
                break;
            }
        }
        if x < span.x1 {
            left.push(Span { x0: x, x1: span.x1 });
        }
    }
}

/// How far a disc of `radius` cells reaches sideways on each of its own rows.
fn disc_reach(radius: i32) -> Vec<i32> {
    (0..=radius)
        .map(|dy| ((radius * radius - dy * dy) as f32).sqrt().floor() as i32)
        .collect()
}

/// Every span pulled in by `width` cells on both sides, dropping what is left of the ones
/// too narrow to survive it.
fn narrowed(spans: &[Span], width: i32, out: &mut Vec<Span>) {
    out.extend(spans.iter().filter_map(|span| {
        let narrow = Span {
            x0: span.x0 + width,
            x1: span.x1 - width,
        };
        (narrow.x0 < narrow.x1).then_some(narrow)
    }));
}

/// The parts both rows cover.
fn intersect(spans: &[Span], other: &[Span], both: &mut Vec<Span>) {
    let (mut a, mut b) = (0, 0);
    while a < spans.len() && b < other.len() {
        let overlap = Span {
            x0: spans[a].x0.max(other[b].x0),
            x1: spans[a].x1.min(other[b].x1),
        };
        if overlap.x0 < overlap.x1 {
            both.push(overlap);
        }
        if spans[a].x1 < other[b].x1 {
            a += 1;
        } else {
            b += 1;
        }
    }
}

/// Whether any two spans of the rows touch or overlap, ends included.
fn neighbouring(spans: &[Span], other: &[Span]) -> bool {
    let (mut a, mut b) = (0, 0);
    while a < spans.len() && b < other.len() {
        if spans[a].adjacent(other[b]) {
            return true;
        }
        if spans[a].x1 < other[b].x1 {
            a += 1;
        } else {
            b += 1;
        }
    }
    false
}
