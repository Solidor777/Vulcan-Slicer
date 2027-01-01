// SPDX-License-Identifier: AGPL-3.0-only
//! Where on the plate the film is pulled hardest: the plate cut into cells, each with the
//! largest pull of a piece of a layer that reaches into it, a suction cup's force counted with
//! the pull of the pieces that close it.
//!
//! Algorithm: each piece's pull is that of [`super::pull`]; a cup's force is a full vacuum over
//! its hole on that layer, as [`super::cups`] reads it, from the layer at which the cup holds
//! resin enough to be named. A hollow that is closed later pulls alike until the layer that
//! closes it. Chosen because one small volume, filled while the layers are read, colours a mesh
//! of any size at any zoom.

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(test)]
mod tests;

use super::cups::{Cups, VACUUM_N_PER_MM2};
use super::extent::{Cells, fewest};
use super::pieces::{Cured, Span};

/// The width and depth of a cell, and the least height of one, millimetres.
const CELL_MM: f64 = 1.0;
/// What one count of a cell stands for, newtons: fine enough to tell thin supports apart, with
/// room for the largest plates.
const UNIT_N: f64 = 0.02;

/// The pull of the parts of a print, cell by cell.
#[derive(Debug, Clone, PartialEq)]
pub struct PullVolume {
    /// The width, depth and height of one cell, millimetres. The first cell starts at the corner
    /// of the plate at the origin.
    pub cell_mm: [f64; 3],
    /// How many cells there are along x, y and z.
    pub size: [u32; 3],
    /// What one count of `cells` stands for, newtons.
    pub unit_n: f64,
    /// The counts, along x first, then y, then z. 0 where nothing is cured.
    pub cells: Arc<Vec<u16>>,
    /// The largest of `cells`.
    largest: u16,
}

impl PullVolume {
    /// The pull in the cell that holds `at_mm`, millimetres on the plate, newtons.
    pub fn pull_n(&self, at_mm: [f64; 3]) -> f64 {
        let cell = [0, 1, 2].map(|axis| {
            let cell = (at_mm[axis] / self.cell_mm[axis]).floor().max(0.0) as u32;
            cell.min(self.size[axis] - 1) as usize
        });
        let [across, along, _] = self.size.map(|cells| cells as usize);
        let at = (cell[2] * along + cell[1]) * across + cell[0];
        f64::from(self.cells[at]) * self.unit_n
    }

    /// The largest pull of any part, newtons.
    pub fn largest_n(&self) -> f64 {
        f64::from(self.largest) * self.unit_n
    }
}

/// Takes the layers of a print from the lowest up and fills a [`PullVolume`].
#[derive(Debug)]
pub struct Grip {
    size: [u32; 3],
    cell_mm: [f64; 3],
    /// The width and depth of the screen, millimetres.
    screen_mm: [f64; 2],
    mirrored: bool,
    layer_mm: f64,
    layers_per_cell: u32,
    cells: Vec<u16>,
    cups: Cups,
    below: Option<Cured>,
    index: u32,
}

impl Grip {
    /// For `layers` layers `layer_mm` millimetres thick on a screen `screen_mm` wide and deep, of
    /// pixels `pixel_mm` along x and y, whose picture is flipped in x when `mirrored`.
    pub fn new(
        screen_mm: [f64; 2],
        pixel_mm: [f64; 2],
        mirrored: bool,
        layer_mm: f64,
        layers: u32,
    ) -> Grip {
        let layers_per_cell = fewest(CELL_MM, layer_mm);
        let size = [
            fewest(screen_mm[0], CELL_MM),
            fewest(screen_mm[1], CELL_MM),
            layers.div_ceil(layers_per_cell).max(1),
        ];
        Grip {
            size,
            cell_mm: [CELL_MM, CELL_MM, f64::from(layers_per_cell) * layer_mm],
            screen_mm,
            mirrored,
            layer_mm,
            layers_per_cell,
            cells: vec![0; size.iter().map(|&cells| cells as usize).product()],
            cups: Cups::new(Cells::of(pixel_mm, layer_mm)),
            below: None,
            index: 0,
        }
    }

    /// Takes the next layer up.
    pub fn push(&mut self, layer: Cured) {
        let index = self.index;
        self.index += 1;
        let below = self.below.as_ref();
        self.cups.push(index, &layer, below, self.layer_mm);
        let step = (index / self.layers_per_cell).min(self.size[2] - 1) as usize;
        let cup_n = self.cup_forces(&layer);
        for span in layer.spans() {
            let piece = span.piece as usize;
            let pull_n = layer.pieces()[piece].pull_n + cup_n[piece];
            let count = (pull_n / UNIT_N).round().clamp(1.0, f64::from(u16::MAX)) as u16;
            for at in self.cells_of(&layer, span, step) {
                self.cells[at] = self.cells[at].max(count);
            }
        }
        self.below = Some(layer);
    }

    /// The volume of the layers taken. A cup too shallow to name adds nothing.
    pub fn finish(self) -> PullVolume {
        PullVolume {
            cell_mm: self.cell_mm,
            size: self.size,
            unit_n: UNIT_N,
            largest: self.cells.iter().copied().max().unwrap_or(0),
            cells: Arc::new(self.cells),
        }
    }

    /// For each piece of `layer`, the force of a vacuum over the holes there of every cup that
    /// it goes round, newtons.
    fn cup_forces(&self, layer: &Cured) -> Vec<f64> {
        let mut of_pieces = vec![0.0; layer.pieces().len()];
        let of_holes: Vec<Option<u32>> = self
            .cups
            .open_below()
            .map(|cup| cup.filter(|&cup| self.cups.deep(cup)))
            .collect();
        if of_holes.iter().all(Option::is_none) {
            return of_pieces;
        }
        let [pixel_x, pixel_y] = layer.pixel_mm();
        let mut forces: HashMap<u32, f64> = HashMap::new();
        for (hole, cup) in (0..).zip(&of_holes) {
            if let Some(cup) = *cup {
                let area_mm2 = layer.holes().middle(hole).0 as f64 * pixel_x * pixel_y;
                *forces.entry(cup).or_default() += area_mm2 * VACUUM_N_PER_MM2;
            }
        }
        let spans = layer.spans();
        let mut walls: Vec<(u32, u32)> = Vec::new();
        let mut read = vec![false; of_holes.len()];
        for gap in layer.holes().gaps() {
            let hole = gap.hole as usize;
            let Some(cup) = of_holes[hole] else {
                continue;
            };
            // Only the first run of a hole is sure to have the piece round it to its left; a
            // later one may have a piece that stands inside the hole.
            if std::mem::replace(&mut read[hole], true) {
                continue;
            }
            // The lit run that ends where the hole starts.
            let before = spans.partition_point(|span| (span.row, span.x0) < (gap.row, gap.x0));
            walls.push((spans[before - 1].piece, cup));
        }
        // A piece round several holes of one cup takes its force once.
        walls.sort_unstable();
        walls.dedup();
        for (piece, cup) in walls {
            of_pieces[piece as usize] += forces[&cup];
        }
        of_pieces
    }

    /// The cells of the step `step` that the lit pixels of `span` reach into.
    fn cells_of(
        &self,
        layer: &Cured,
        span: &Span,
        step: usize,
    ) -> impl Iterator<Item = usize> + use<> {
        let [pixel_x, pixel_y] = layer.pixel_mm();
        let [width, depth] = self.screen_mm;
        let (mut left, mut right) = (f64::from(span.x0) * pixel_x, f64::from(span.x1) * pixel_x);
        if self.mirrored {
            (left, right) = (width - right, width - left);
        }
        // Rows run from the far edge of the plate to the near one.
        let far = depth - f64::from(span.row) * pixel_y;
        let cell = |at_mm: f64, axis: usize| {
            ((at_mm / CELL_MM).floor().max(0.0) as usize).min(self.size[axis] as usize - 1)
        };
        // A hair inside, so that a run that ends on the side of a cell stays out of the next.
        const HAIR: f64 = 1e-6;
        let across = cell(left + HAIR, 0)..=cell(right - HAIR, 0);
        let along = cell(far - pixel_y + HAIR, 1)..=cell(far - HAIR, 1);
        let [wide, deep, _] = self.size.map(|cells| cells as usize);
        along.flat_map(move |y| {
            let row = (step * deep + y) * wide;
            across.clone().map(move |x| row + x)
        })
    }
}
