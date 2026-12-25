// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The pieces of a layer that stand on nothing, read on a grid finer than any printer's pixel.

use glam::{Vec2, Vec3};

use super::detect::REFERENCE_RISE_MM;
use super::field::{Field, Grid};

/// The least piece standing on nothing that is an island, mm2; anything smaller reads as not
/// there.
const DUST_MM2: f32 = 0.005;

/// How far inside an island a tip stands to hold it, mm; an island too thin for that is held by a
/// tip anywhere on it.
const SEAT_MM: f32 = 0.06;

/// A part of the model that begins in the air at some layer.
#[derive(Debug, Clone)]
pub struct Island {
    /// What of it lies [`SEAT_MM`] in from its rim, or all of it where nothing does.
    seat: Field,
    grid: Grid,
    /// The height of the cut that first shows it, millimetres.
    plane_mm: f32,
    layer_mm: f32,
    /// Where its support goes: the lowest model point on it, else its middle.
    pub at: Vec3,
    /// The area of the layer it begins with, mm2.
    pub area_mm2: f32,
}

impl Island {
    /// The island `piece` of the cut at `plane_mm`; `lows` are the model's low points.
    pub(super) fn new(
        piece: &Field,
        grid: Grid,
        plane_mm: f32,
        layer_mm: f32,
        lows: &[Vec3],
    ) -> Self {
        let inner = piece.shrunk(grid.cells_of(SEAT_MM));
        let seat = if inner.is_empty() {
            piece.clone()
        } else {
            inner
        };
        let lowest = lows
            .iter()
            .filter(|low| (plane_mm - REFERENCE_RISE_MM..=plane_mm).contains(&low.z))
            .filter(|low| {
                let [x, y] = grid.cell_of(low.truncate());
                seat.contains(x, y)
            })
            .min_by(|a, b| a.z.total_cmp(&b.z))
            .copied();
        let at = lowest.unwrap_or_else(|| middle(&seat, grid).extend(plane_mm - 0.5 * layer_mm));
        Self {
            at,
            area_mm2: grid.area_mm2(piece.cell_count()),
            seat,
            grid,
            plane_mm,
            layer_mm,
        }
    }

    /// Whether a tip stands on the island itself: on its seat, no higher than the cut that first
    /// shows it and no more than two layers under that.
    pub fn held_by(&self, tip: Vec3) -> bool {
        let [x, y] = self.grid.cell_of(tip.truncate());
        let bottom_mm = self.plane_mm - 2.0 * self.layer_mm;
        (bottom_mm - 1e-4..=self.plane_mm + 1e-4).contains(&tip.z) && self.seat.contains(x, y)
    }
}

/// The middle of the cell of `seat` nearest the mean of its cells, in plate millimetres.
fn middle(seat: &Field, grid: Grid) -> Vec2 {
    let cells = || {
        seat.rows().flat_map(move |(y, spans)| {
            spans
                .iter()
                .flat_map(move |span| (span.x0..span.x1).map(move |x| grid.centre_mm(x, y)))
        })
    };
    let (mut sum, mut count) = (Vec2::ZERO, 0u32);
    for cell in cells() {
        sum += cell;
        count += 1;
    }
    let mean = sum / count.max(1) as f32;
    cells()
        .min_by(|a, b| {
            a.distance_squared(mean)
                .total_cmp(&b.distance_squared(mean))
        })
        .unwrap_or(mean)
}

/// The pieces of `field` that touch nothing of `below`, corner to corner included.
pub(super) fn standing_on_nothing(field: &Field, below: &Field) -> Vec<Field> {
    let fresh = field.without(below);
    let carried = field.without(&fresh);
    // Most of what a layer adds is a sliver along a wall, every cell of it beside the wall.
    if fresh.uncarried_by(&carried, 1).is_empty() {
        return Vec::new();
    }
    let mut pieces = fresh.pieces();
    pieces.retain(|piece| !piece.adjoins(&carried));
    pieces
}

/// Takes the pieces too small to be islands out of `pieces` and returns them together: nothing
/// stands on them, since a printed stack may never cure them at all.
pub(super) fn take_dust(pieces: &mut Vec<Field>, grid: Grid) -> Field {
    let mut dust = Field::default();
    pieces.retain(|piece| {
        let kept = grid.area_mm2(piece.cell_count()) >= DUST_MM2;
        if !kept {
            dust = dust.with(piece);
        }
        kept
    });
    dust
}
