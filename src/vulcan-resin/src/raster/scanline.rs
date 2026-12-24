// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors

use std::cmp::Ordering;

use glam::Vec2;

use super::runs::RunsBuilder;

/// One non-horizontal contour segment, ready to be crossed by a sample line. Horizontal segments
/// never cross a sample line and would put a crossing at every vertex of a flat edge.
pub(crate) struct Edge {
    pub(crate) y_min: f32,
    pub(crate) y_max: f32,
    x_at_y_min: f32,
    /// Change in x per unit of y, so a crossing is one multiply-add.
    inv_slope: f32,
    /// +1 where the segment runs up the image, -1 where it runs down, so that a ring
    /// with the solid on its left counts positive.
    pub(crate) direction: i32,
}

impl Edge {
    fn new(from: Vec2, to: Vec2) -> Option<Self> {
        let direction = if to.y > from.y { -1 } else { 1 };
        let (low, high) = if to.y > from.y {
            (from, to)
        } else {
            (to, from)
        };
        // A segment with no vertical extent cannot be crossed by a sample line.
        if low.y >= high.y {
            return None;
        }
        Some(Self {
            y_min: low.y,
            y_max: high.y,
            x_at_y_min: low.x,
            inv_slope: (high.x - low.x) / (high.y - low.y),
            direction,
        })
    }

    pub(crate) fn x_at(&self, y: f32) -> f32 {
        (y - self.y_min).mul_add(self.inv_slope, self.x_at_y_min)
    }

    /// The leftmost x the edge reaches between `top` and `bottom`.
    fn left_in(&self, top: f32, bottom: f32) -> f32 {
        let (top, bottom) = (top.max(self.y_min), bottom.min(self.y_max));
        self.x_at(top).min(self.x_at(bottom))
    }
}

/// Sorts what is already almost in order: an insertion sort, linear while little moves, that
/// hands over to a full sort once moves pass `SHIFTS_PER_ITEM` an item.
pub(crate) fn sort_nearly_sorted<T: Copy, K: PartialOrd>(items: &mut [T], key: impl Fn(&T) -> K) {
    let mut budget = items.len() * SHIFTS_PER_ITEM;
    for next in 1..items.len() {
        let item = items[next];
        let item_key = key(&item);
        let mut at = next;
        while at > 0 && key(&items[at - 1]) > item_key {
            if budget == 0 {
                items[at] = item;
                items.sort_unstable_by(|a, b| {
                    key(a).partial_cmp(&key(b)).unwrap_or(Ordering::Equal)
                });
                return;
            }
            budget -= 1;
            items[at] = items[at - 1];
            at -= 1;
        }
        items[at] = item;
    }
}

/// Moves an item may cost `sort_nearly_sorted` on average before a full sort is cheaper.
const SHIFTS_PER_ITEM: usize = 4;

/// Builds the edge table of the rings, closing edges included, sorted by the top of each edge so
/// the sweep can take them in order. `reversed` runs every ring the other way, for points that
/// were mirrored.
pub(crate) fn edges_of(points: &[Vec2], ring_ends: &[u32], reversed: bool) -> Vec<Edge> {
    let mut edges = Vec::with_capacity(points.len());
    let mut start = 0;
    for &end in ring_ends {
        let ring = &points[start..end as usize];
        start = end as usize;
        for (index, &from) in ring.iter().enumerate() {
            let to = ring[(index + 1) % ring.len()];
            edges.extend(if reversed {
                Edge::new(to, from)
            } else {
                Edge::new(from, to)
            });
        }
    }
    edges.sort_unstable_by(|a, b| a.y_min.total_cmp(&b.y_min));
    edges
}

/// Walks the image downwards, keeping the edges that currently matter. Rows and sample lines must
/// both be asked for in increasing order: one pass over the edge table.
pub(crate) struct Sweep<'a> {
    edges: &'a [Edge],
    next: usize,
    active: Vec<usize>,
    crossings: Vec<(f32, i32)>,
}

impl<'a> Sweep<'a> {
    pub(crate) fn new(edges: &'a [Edge]) -> Self {
        Self {
            edges,
            next: 0,
            active: Vec::new(),
            crossings: Vec::new(),
        }
    }

    /// Spans of the sample line at height `y` that the positive winding rule calls solid.
    pub(crate) fn spans_at(&mut self, y: f32) -> impl Iterator<Item = (f32, f32)> + '_ {
        while let Some(edge) = self.edges.get(self.next) {
            if edge.y_min > y {
                break;
            }
            self.active.push(self.next);
            self.next += 1;
        }
        // An edge covers [y_min, y_max), so a vertex shared by two edges is crossed once.
        let edges = self.edges;
        self.active.retain(|&index| edges[index].y_max > y);

        self.crossings.clear();
        self.crossings.extend(
            self.active
                .iter()
                .map(|&index| (edges[index].x_at(y), edges[index].direction)),
        );
        self.crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));

        spans(&self.crossings)
    }

    /// The edges crossing the pixel row `row`, that is `[row, row + 1)`.
    pub(crate) fn active_in_row(&mut self, row: u32) -> impl Iterator<Item = &Edge> + '_ {
        let (top, bottom) = (row as f32, (row + 1) as f32);
        while let Some(edge) = self.edges.get(self.next) {
            if edge.y_min >= bottom {
                break;
            }
            self.active.push(self.next);
            self.next += 1;
        }
        let edges = self.edges;
        self.active.retain(|&index| edges[index].y_max > top);
        // Left to right, the deltas they leave come out nearly sorted for `emit_row`.
        let left = |index: &usize| edges[*index].left_in(top, bottom);
        sort_nearly_sorted(&mut self.active, left);

        self.active.iter().map(move |&index| &edges[index])
    }
}

/// Pairs crossings into solid spans by the positive winding rule. Positive rather than non-zero so
/// that a ring running the other way takes material away wherever it lands.
fn spans(crossings: &[(f32, i32)]) -> impl Iterator<Item = (f32, f32)> + '_ {
    let mut winding = 0;
    let mut start = 0.0;
    crossings.iter().filter_map(move |&(x, direction)| {
        let solid = winding > 0;
        if !solid {
            start = x;
        }
        winding += direction;
        (solid && winding <= 0).then_some((start, x))
    })
}

/// Coverage differences of one pixel row: at pixel `index` the coverage changes by `delta`.
/// Only touched pixels are described, so a solid interior is free.
pub(crate) type Deltas = Vec<(u32, f32)>;

/// Adds a span as whole pixels, lighting those whose centre the span contains.
pub(crate) fn add_span_binary(deltas: &mut Deltas, width_px: u32, span: (f32, f32)) {
    let (start, end) = span;
    let first = (start - 0.5).ceil().max(0.0) as u32;
    let last = ((end - 0.5).ceil().max(0.0) as u32).min(width_px);
    if last > first {
        deltas.push((first, 1.0));
        deltas.push((last, -1.0));
    }
}

/// Turns the differences of one row into runs of equal grey appended to `out`, leaving `deltas`
/// empty. `row_start` is the row's first pixel index within the layer.
pub(crate) fn emit_row(deltas: &mut Deltas, width_px: u32, row_start: u32, out: &mut RunsBuilder) {
    sort_nearly_sorted(deltas, |&(index, _)| index);

    let mut winding = 0.0f32;
    let mut cursor = 0;
    while let Some(&(index, _)) = deltas.get(cursor) {
        if index >= width_px {
            break;
        }
        // Every difference at this pixel lands before the pixel's value is read.
        while let Some(&(at, delta)) = deltas.get(cursor) {
            if at != index {
                break;
            }
            winding += delta;
            cursor += 1;
        }

        let next = deltas
            .get(cursor)
            .map_or(width_px, |&(at, _)| at.min(width_px));
        out.pad_to(row_start + index);
        out.push(next - index, shade(winding));
    }
    deltas.clear();
}

/// Coverage as the nearest 8-bit grey, the exact share of the pixel. A winding of zero or less is
/// air, and one above one is solid.
fn shade(winding: f32) -> u8 {
    (winding.clamp(0.0, 1.0) * 255.0).round() as u8
}
