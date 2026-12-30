// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The pieces of a layer that stand on nothing, read on a grid of 0.02 mm: about the smallest
//! pixel of the built-in machines, not finer than every one.

use glam::Vec3;

use super::detect::REFERENCE_RISE_MM;
use super::field::{Field, Grid, Span};
use super::sample::middle_of;

/// The least piece standing on nothing that is an island, mm2; anything smaller reads as not
/// there.
const DUST_MM2: f32 = 0.005;

/// How far inside an island a tip stands to hold it, mm; an island too thin for that is held by a
/// tip anywhere on it.
const SEAT_MM: f32 = 0.06;

/// A tip this near the place of an island's support holds it, mm.
const AT_MM: f32 = 0.1;

/// How far from the first cells of an island its low point may lie, in cells: the cells of a
/// leaning point begin a little past the point.
const LOW_REACH: i32 = 5;

/// An area that stands on nothing together with what is under it of pieces too small to be
/// islands.
pub(super) struct Trace {
    cells: Field,
    /// The height of the lowest cut that shows any of it, millimetres.
    start_mm: f32,
}

impl Trace {
    /// The trace of `piece` of the cut at `plane_mm`, over the traces of the specks under it.
    pub fn of(piece: &Field, plane_mm: f32, under: &[Trace]) -> Self {
        let mut trace = Self {
            cells: piece.clone(),
            start_mm: plane_mm,
        };
        for below in under.iter().filter(|below| below.cells.adjoins(piece)) {
            trace.cells = trace.cells.with(&below.cells);
            trace.start_mm = trace.start_mm.min(below.start_mm);
        }
        trace
    }

    /// Whether `at` is within [`LOW_REACH`] cells of the trace.
    fn reaches(&self, grid: Grid, at: Vec3) -> bool {
        let [x, y] = grid.cell_of(at.truncate());
        let cell = Field::of_spans(vec![(y, Span { x0: x, x1: x + 1 })]);
        cell.uncarried_by(&self.cells, LOW_REACH).is_empty()
    }
}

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
    /// The island `piece` of the cut at `plane_mm`, traced down to where it starts; `lows` are
    /// the model's low points.
    pub(super) fn new(
        piece: &Field,
        trace: &Trace,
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
            .filter(|low| (trace.start_mm - REFERENCE_RISE_MM..=plane_mm).contains(&low.z))
            .filter(|low| trace.reaches(grid, **low))
            .min_by(|a, b| a.z.total_cmp(&b.z))
            .copied();
        let at = lowest.unwrap_or_else(|| {
            let [x, y] = middle_of(&seat).unwrap_or_default();
            grid.centre_mm(x, y).extend(plane_mm - 0.5 * layer_mm)
        });
        Self {
            at,
            area_mm2: grid.area_mm2(piece.cell_count()),
            seat,
            grid,
            plane_mm,
            layer_mm,
        }
    }

    /// Whether a tip stands on the island itself: at the place its support goes, or on its seat,
    /// no higher than the cut that first shows it and no more than two layers under that.
    pub fn held_by(&self, tip: Vec3) -> bool {
        if tip.distance(self.at) <= AT_MM {
            return true;
        }
        let [x, y] = self.grid.cell_of(tip.truncate());
        let bottom_mm = self.plane_mm - 2.0 * self.layer_mm;
        (bottom_mm - 1e-4..=self.plane_mm + 1e-4).contains(&tip.z) && self.seat.contains(x, y)
    }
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

/// Takes the pieces too small to be islands out of `pieces` and returns them: nothing stands on
/// them, since a printed stack may never cure them at all.
pub(super) fn take_dust(pieces: &mut Vec<Field>, grid: Grid) -> Vec<Field> {
    pieces
        .extract_if(.., |piece| grid.area_mm2(piece.cell_count()) < DUST_MM2)
        .collect()
}
