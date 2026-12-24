// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors

use super::scanline::{Deltas, Edge};

/// Adds what an edge covers of each pixel it crosses in one row, signed by the edge's direction,
/// so the running sum along the row is the winding number weighted by the covered share.
///
/// Algorithm: exact-area coverage by signed-area accumulation, as in the font rasterisers
/// `font-rs` and `stb_truetype`. Chosen because it needs no samples inside a pixel and its cost
/// follows the edges, not the width of the screen.
pub(crate) fn add_edge_row(deltas: &mut Deltas, width_px: u32, row: u32, edge: &Edge) {
    let top = (row as f32).max(edge.y_min);
    let bottom = ((row + 1) as f32).min(edge.y_max);
    let height = bottom - top;
    if height <= 0.0 {
        return;
    }

    // Clamping X to the screen is what clips the layer to it: the part of an edge
    // that runs off the side is flattened onto it, which keeps the area a row deposits
    // summing to zero and so keeps the winding closed.
    let width = width_px as f32;
    let x = edge.x_at(top).clamp(0.0, width);
    let x_next = edge.x_at(bottom).clamp(0.0, width);

    spread(deltas, width_px, x, x_next, height * edge.direction as f32);
}

/// Spreads `area` over the pixels of one row that the segment from `x` to `x_next` crosses. Columns
/// are relative to the row; `emit_row` places the row in the layer.
fn spread(deltas: &mut Deltas, width_px: u32, x: f32, x_next: f32, area: f32) {
    let (left, right) = if x < x_next { (x, x_next) } else { (x_next, x) };
    let left_floor = left.floor();
    let right_ceil = right.ceil();
    let (first, last) = (left_floor as u32, right_ceil as u32);

    // A pixel past the end of the row takes no light, so its share is dropped rather than
    // wrapped onto the row below.
    let mut deposit = |column: u32, share: f32| {
        if column < width_px {
            deltas.push((column, share));
        }
    };

    if last <= first + 1 {
        // The segment stays inside one pixel: its area splits between that pixel and the
        // next by where its midpoint sits, which is exact for a straight segment.
        let middle = 0.5f32.mul_add(x + x_next, -left_floor);
        deposit(first, area * (1.0 - middle));
        deposit(first + 1, area * middle);
        return;
    }

    // The segment crosses several pixels. Its slope is constant, so the area it puts in
    // each one is a triangle at either end and a constant slab in between.
    let inverse_run = (right - left).recip();
    let left_fraction = left - left_floor;
    let first_share = 0.5 * inverse_run * (1.0 - left_fraction) * (1.0 - left_fraction);
    let right_fraction = right - right_ceil + 1.0;
    let last_share = 0.5 * inverse_run * right_fraction * right_fraction;

    deposit(first, area * first_share);
    if last == first + 2 {
        deposit(first + 1, area * (1.0 - first_share - last_share));
    } else {
        let second = inverse_run * (1.5 - left_fraction);
        deposit(first + 1, area * (second - first_share));
        for column in first + 2..last - 1 {
            deposit(column, area * inverse_run);
        }
        let before_last = (last - first - 3) as f32 * inverse_run + second;
        deposit(last - 1, area * (1.0 - before_last - last_share));
    }
    deposit(last, area * last_share);
}
