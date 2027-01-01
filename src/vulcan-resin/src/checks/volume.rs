// SPDX-License-Identifier: AGPL-3.0-only
//! Where on the plate the film is pulled hardest: the plate cut into cells, each with the
//! largest pull of a piece of a layer that reaches into it, and a suction cup's force added to
//! the pieces that close it.
//!
//! Algorithm: each piece's pull is that of [`super::pull`]; a cup's force is a full vacuum over
//! its hole on that layer, as [`super::cups`] reads it. Chosen because one small volume, filled
//! while the layers are read, colours a mesh of any size at any zoom.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[cfg(test)]
mod tests;

use super::cups::{Cups, VACUUM_N_PER_MM2};
use super::extent::{Cells, fewest};
use super::pieces::{Cured, Span};
use super::pockets::Pockets;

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
        f64::from(self.cells.iter().copied().max().unwrap_or(0)) * self.unit_n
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
    /// The force each cup adds to each cell of its walls, newtons.
    walls: HashMap<(usize, u32), f64>,
    cups: Cups,
    pockets: Pockets,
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
        let extent = Cells::of(pixel_mm, layer_mm);
        Grip {
            size,
            cell_mm: [CELL_MM, CELL_MM, f64::from(layers_per_cell) * layer_mm],
            screen_mm,
            mirrored,
            layer_mm,
            layers_per_cell,
            cells: vec![0; size.iter().map(|&cells| cells as usize).product()],
            walls: HashMap::new(),
            cups: Cups::new(extent),
            pockets: Pockets::new(extent),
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
        self.pockets
            .push(index, &layer, below, self.cups.of_holes(), self.layer_mm);
        let step = (index / self.layers_per_cell).min(self.size[2] - 1) as usize;
        let walls = self.wall_forces(&layer);
        for span in layer.spans() {
            let pull_n = layer.pieces()[span.piece as usize].pull_n;
            let count = (pull_n / UNIT_N).round().clamp(1.0, f64::from(u16::MAX)) as u16;
            let cups = walls.get(&span.piece);
            for at in self.cells_of(&layer, span, step) {
                self.cells[at] = self.cells[at].max(count);
                for &(cup, force_n) in cups.into_iter().flatten() {
                    let held = self.walls.entry((at, cup)).or_default();
                    *held = held.max(force_n);
                }
            }
        }
        self.below = Some(layer);
    }

    /// The volume of the layers taken. A cup too shallow to name, and a hollow closed all round,
    /// add nothing.
    pub fn finish(mut self) -> PullVolume {
        let (_, closed): (_, HashSet<u32>) = self.pockets.found();
        let cups = self.cups.kept(&closed);
        for ((at, cup), force_n) in self.walls {
            if cups.contains(&cup) {
                let more = (force_n / UNIT_N).round() as u16;
                self.cells[at] = self.cells[at].saturating_add(more);
            }
        }
        PullVolume {
            cell_mm: self.cell_mm,
            size: self.size,
            unit_n: UNIT_N,
            cells: Arc::new(self.cells),
        }
    }

    /// For each piece of `layer` that goes round a cup's hole on it, those cups with the force of a
    /// vacuum over their holes there, newtons.
    fn wall_forces(&self, layer: &Cured) -> HashMap<u32, Vec<(u32, f64)>> {
        let mut walls: HashMap<u32, Vec<(u32, f64)>> = HashMap::new();
        let of_holes: Vec<Option<u32>> = self.cups.open_below().collect();
        if of_holes.iter().all(Option::is_none) {
            return walls;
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
            let piece = spans[before - 1].piece;
            let held = walls.entry(piece).or_default();
            if held.iter().all(|&(other, _)| other != cup) {
                held.push((cup, forces[&cup]));
            }
        }
        walls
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
