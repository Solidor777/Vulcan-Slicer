// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors

use std::ops::Range;

use glam::Vec2;

use super::area::add_edge_row;
use super::runs::{LayerRuns, RunsBuilder};
use super::scanline::{Deltas, Edge, Sweep, add_span_binary, edges_of, emit_row};
use super::{Rings, Screen};

/// One cut's rings drawn on their own, by covered share where `smooth`, else by pixel centres.
pub(super) fn cut(rings: Rings<'_>, screen: &Screen, smooth: bool) -> LayerRuns {
    let [width_px, height_px] = screen.pixels;
    let points = in_pixels(rings.points, screen);
    let mut runs = LayerRuns::builder(width_px, height_px);

    // A layer starts dark, so one that touches no pixel is already finished: its builder closes
    // as a single dark run over the whole screen.
    if let Some(rows) = touched_rows(&points, height_px) {
        // Counting rows from the far edge is one reflection and mirroring x a second, so an
        // unmirrored screen turns every ring the other way round.
        let edges = edges_of(&points, rings.ring_ends, !screen.mirrored);
        if smooth {
            fill_by_area(&mut runs, &edges, rows, width_px);
        } else {
            fill_by_centre(&mut runs, &edges, rows, width_px);
        }
    }
    runs.finish()
}

/// Plate millimetres on the screen's pixel grid, row 0 at the far edge of the plate.
fn in_pixels(points: &[Vec2], screen: &Screen) -> Vec<Vec2> {
    let [width, height] = screen.pixels.map(f64::from);
    let [per_mm_x, per_mm_y] = [width / screen.size_mm[0], height / screen.size_mm[1]];
    points
        .iter()
        .map(|point| {
            let x = f64::from(point.x) * per_mm_x;
            let x = if screen.mirrored { width - x } else { x };
            let y = height - f64::from(point.y) * per_mm_y;
            Vec2::new(x as f32, y as f32)
        })
        .collect()
}

/// The rows the layer can reach, clamped to the screen, or `None` when it reaches none. Other rows
/// stay dark and are padded in one run: cost follows the part, not the screen.
fn touched_rows(points: &[Vec2], height_px: u32) -> Option<Range<u32>> {
    let (min, max) = points
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), point| {
            (min.min(point.y), max.max(point.y))
        });
    if min > max {
        return None;
    }

    let extent = height_px as f32;
    let start = min.floor().clamp(0.0, extent) as u32;
    let end = max.ceil().clamp(0.0, extent) as u32;
    (start < end).then_some(start..end)
}

/// Grey in proportion to the exact area of each pixel the layer covers.
fn fill_by_area(out: &mut RunsBuilder, edges: &[Edge], rows: Range<u32>, width_px: u32) {
    let mut sweep = Sweep::new(edges);
    let mut deltas = Deltas::new();

    for row in rows {
        for edge in sweep.active_in_row(row) {
            add_edge_row(&mut deltas, width_px, row, edge);
        }
        emit_row(&mut deltas, width_px, row * width_px, out);
    }
}

/// Whole pixels, lit where the layer covers the centre of the row.
fn fill_by_centre(out: &mut RunsBuilder, edges: &[Edge], rows: Range<u32>, width_px: u32) {
    let mut sweep = Sweep::new(edges);
    let mut deltas = Deltas::new();

    for row in rows {
        for span in sweep.spans_at(row as f32 + 0.5) {
            add_span_binary(&mut deltas, width_px, span);
        }
        emit_row(&mut deltas, width_px, row * width_px, out);
    }
}
