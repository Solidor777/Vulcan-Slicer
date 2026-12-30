// SPDX-License-Identifier: AGPL-3.0-only
//! The surfaces of a model that hang, as height maps: one for each face the overhanging pieces
//! of the layers make, and one for the layer each island begins with.
//!
//! Source: the height maps of `tracedWalls` of support-fins, filled here from the layers in
//! place of the triangles. Chosen because the layers already tell what hangs, also of a broken
//! mesh, and because the sheets and the spots then come from one reading.

use std::collections::BTreeMap;

use glam::Vec3;

use super::faces::Faces;
use super::field::{Field, Grid};

/// The side of a cell of a [`Sheet`], millimetres.
pub const SHEET_CELL_MM: f32 = 1.0;

/// One hanging surface seen from below: a height for each plate cell of [`SHEET_CELL_MM`] it
/// covers, row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    /// The plate cell of the first entry: its column and row, counted in cells from the plate's
    /// origin.
    pub first: [i32; 2],
    /// The cells of one row.
    pub width: usize,
    /// The height of the surface in each cell, millimetres; infinite where the surface is not.
    pub heights_mm: Vec<f32>,
}

impl Sheet {
    /// The middle of each cell of the surface, at the cell's height, millimetres, row by row.
    pub fn cells(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.heights_mm
            .iter()
            .enumerate()
            .filter(|(_, height)| height.is_finite())
            .map(|(at, &height)| {
                let column = self.first[0] + (at % self.width) as i32;
                let row = self.first[1] + (at / self.width) as i32;
                Vec3::new(
                    (column as f32 + 0.5) * SHEET_CELL_MM,
                    (row as f32 + 0.5) * SHEET_CELL_MM,
                    height,
                )
            })
    }

    /// The area of its cells, mm2.
    pub fn area_mm2(&self) -> f32 {
        self.cells().count() as f32 * SHEET_CELL_MM * SHEET_CELL_MM
    }
}

/// How many cells of `piece`, on `grid`, lie in each sheet cell, given as row and column.
pub(super) fn counts(piece: &Field, grid: Grid) -> Vec<([i32; 2], u32)> {
    let fine = grid.cells_of(SHEET_CELL_MM);
    let mut counts = BTreeMap::new();
    for (y, row) in piece.rows() {
        for span in row {
            let mut x = span.x0;
            while x < span.x1 {
                let column = x.div_euclid(fine);
                let end = span.x1.min((column + 1) * fine);
                *counts.entry([y.div_euclid(fine), column]).or_insert(0) += (end - x) as u32;
                x = end;
            }
        }
    }
    counts.into_iter().collect()
}

/// Whether `count` cells of `grid` are at least half of a sheet cell.
fn half(count: u32, grid: Grid) -> bool {
    let fine = grid.cells_of(SHEET_CELL_MM) as u32;
    2 * count >= fine * fine
}

/// The sheet of the level surface `piece`, on `grid`, at height `z`; none when it covers no sheet
/// cell by half.
pub(super) fn level(piece: &Field, grid: Grid, z: f32) -> Option<Sheet> {
    let cells: Vec<([i32; 2], f32)> = counts(piece, grid)
        .into_iter()
        .filter(|&(_, count)| half(count, grid))
        .map(|(cell, _)| (cell, z))
        .collect();
    (!cells.is_empty()).then(|| sheet(&cells))
}

/// What the layers taken so far have put in the cells of the sheets of one ask.
#[derive(Default)]
pub(super) struct Tally {
    /// A piece, a sheet cell as row and column, the grid cells of the piece in it and the height
    /// of its layer.
    seen: Vec<(u32, [i32; 2], u32, f32)>,
    /// The [`level`] sheets, which are whole from the start.
    pub level: Vec<Sheet>,
}

impl Tally {
    /// Takes the [`counts`] of piece `id`, which lies on the layer at `z`.
    pub fn add(&mut self, id: u32, z: f32, counts: &[([i32; 2], u32)]) {
        self.seen
            .extend(counts.iter().map(|&(cell, count)| (id, cell, count, z)));
    }

    /// The level sheets and the sheet of each face, from the lowest up. A cell belongs to a face's
    /// when at least half of its cells of `grid` overhang, and `lets` passes the cells of the face
    /// and the cell's lowest height.
    pub fn sheets(
        mut self,
        faces: &mut Faces,
        grid: Grid,
        lets: impl Fn(u64, f32) -> bool,
    ) -> Vec<Sheet> {
        for entry in &mut self.seen {
            entry.0 = faces.root(entry.0);
        }
        self.seen.sort_by_key(|&(face, cell, ..)| (face, cell));
        let mut sheets = std::mem::take(&mut self.level);
        for face in self.seen.chunk_by(|a, b| a.0 == b.0) {
            let face_cells = faces.cells(face[0].0);
            let cells: Vec<([i32; 2], f32)> = face
                .chunk_by(|a, b| a.1 == b.1)
                .filter_map(|cell| {
                    let count: u32 = cell.iter().map(|&(_, _, count, _)| count).sum();
                    let height = cell.iter().fold(f32::INFINITY, |low, &(.., z)| low.min(z));
                    (half(count, grid) && lets(face_cells, height)).then_some((cell[0].1, height))
                })
                .collect();
            if !cells.is_empty() {
                sheets.push(sheet(&cells));
            }
        }
        let lowest = |sheet: &Sheet| {
            sheet
                .heights_mm
                .iter()
                .fold(f32::INFINITY, |low, &height| low.min(height))
        };
        sheets.sort_by(|a, b| {
            lowest(a)
                .total_cmp(&lowest(b))
                .then_with(|| [a.first[1], a.first[0]].cmp(&[b.first[1], b.first[0]]))
        });
        sheets
    }
}

/// The sheet of `cells`, each a row and column with its height; there is at least one.
fn sheet(cells: &[([i32; 2], f32)]) -> Sheet {
    let (mut low, mut high) = ([i32::MAX; 2], [i32::MIN; 2]);
    for &([row, column], _) in cells {
        low = [low[0].min(column), low[1].min(row)];
        high = [high[0].max(column), high[1].max(row)];
    }
    let width = (high[0] - low[0] + 1) as usize;
    let mut heights_mm = vec![f32::INFINITY; width * (high[1] - low[1] + 1) as usize];
    for &([row, column], height) in cells {
        heights_mm[(row - low[1]) as usize * width + (column - low[0]) as usize] = height;
    }
    Sheet {
        first: low,
        width,
        heights_mm,
    }
}

#[cfg(test)]
mod tests;
