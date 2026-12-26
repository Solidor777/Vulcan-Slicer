// SPDX-License-Identifier: AGPL-3.0-only
//! The signed distance to the surface of a model on a sparse grid, and the surfaces at a
//! distance from it.

use std::ops::Range;

use glam::{DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_task::{Cancelled, TaskContext};

use crate::ShapeError;
pub(crate) use shells::joined;

mod build;
mod extract;
mod grid;
mod scatter;
mod sdf;
mod shells;
mod sign;
mod sweep;
mod winding;

#[cfg(test)]
mod tests;

vulcan_prof::group!(DISTANCE, "distance");

/// The most cells one grid stores, at two bytes each. A fixed number, so that every machine
/// takes the same cell size.
pub const MOST_CELLS: u64 = 600_000_000;

/// The cells the band is stored beyond the reach, so that the values on both sides of a surface
/// at the reach are still distances.
const MARGIN_CELLS: f64 = 2.0;

/// The tiles one piece of a parallel loop takes.
const TILE_PIECE: usize = 16;

/// The signed distance to a surface on a sparse grid near it, mm; below 0 inside.
pub struct DistanceGrid {
    sdf: sdf::Sdf,
    reach_mm: f32,
}

/// The cells short of a depth from which the distances of a grid for that depth are exact: the
/// corners of a cell the surface at the depth crosses lie at most the cell's diagonal short of it.
const EXACT_CELLS: f64 = 2.0;

impl DistanceGrid {
    /// The solid that the shells of `meshes` enclose together, in the coordinates of the meshes
    /// times `size`, axis by axis. The distance is exact near the surface up to `reach_mm` on
    /// both sides. The cell is `cell_mm`, or larger when the grid would pass [`MOST_CELLS`].
    ///
    /// Shells that overlap count once, and a shell that faces inwards inside another stays a
    /// hollow. A face that reaches only partly into another shell stays whole, so near its buried
    /// part the distance is that to the face, not to the outside of the solid.
    pub fn of(
        meshes: &[&Mesh],
        size: DVec3,
        cell_mm: f64,
        reach_mm: f64,
        task: &TaskContext,
    ) -> Result<DistanceGrid, ShapeError> {
        DistanceGrid::build(meshes, size, cell_mm, (reach_mm, false), task)
    }

    /// The grid [`DistanceGrid::of`] makes with a reach of `depth_mm`, for the surface that far
    /// inside and no other: `surface(-depth_mm)` is the same, and nearer the surface of the solid
    /// neither the distances nor the sides are worked out, so it is made much faster.
    pub(crate) fn of_depth(
        meshes: &[&Mesh],
        size: DVec3,
        cell_mm: f64,
        depth_mm: f64,
        task: &TaskContext,
    ) -> Result<DistanceGrid, ShapeError> {
        DistanceGrid::build(meshes, size, cell_mm, (depth_mm, true), task)
    }

    fn build(
        meshes: &[&Mesh],
        size: DVec3,
        cell_mm: f64,
        (reach_mm, deep_only): (f64, bool),
        task: &TaskContext,
    ) -> Result<DistanceGrid, ShapeError> {
        vulcan_prof::scope!(DISTANCE, "shape.distance");
        task.check()?;
        let mut whole = shells::joined(meshes.iter().copied());
        for corner in &mut whole.vertices {
            *corner = (corner.as_dvec3() * size).as_vec3();
        }
        let cell = fitting_cell(&whole, cell_mm, reach_mm);
        let band = reach_mm + MARGIN_CELLS * cell;
        let exact_from = if deep_only {
            (reach_mm - EXACT_CELLS * cell).max(0.0)
        } else {
            0.0
        };
        Ok(DistanceGrid {
            sdf: build::build(&whole, cell as f32, (exact_from as f32, band as f32), task)?,
            reach_mm: reach_mm as f32,
        })
    }

    /// The side of one cell of the grid, mm.
    pub fn cell_mm(&self) -> f64 {
        f64::from(self.sdf.grid().voxel_mm)
    }

    /// The cells the grid stores.
    pub fn cells(&self) -> u64 {
        (self.sdf.tile_count() * sdf::TILE_VALUES) as u64
    }

    /// The closed surface at `level_mm` from the one the grid is of, facing out of the lower
    /// side, in sized coordinates. `level_mm` lies within the reach.
    pub fn surface(&self, level_mm: f64, task: &TaskContext) -> Result<Mesh, Cancelled> {
        vulcan_prof::scope!(DISTANCE, "shape.distance.surface");
        extract::extract(&self.sdf, level_mm as f32, task)
    }

    /// The distance at `point`, mm, interpolated between the cells and clamped to the reach.
    pub fn at(&self, point: Vec3) -> f32 {
        self.sdf.sample(point).clamp(-self.reach_mm, self.reach_mm)
    }
}

/// The cell, `cell_mm` or larger, at which the grid around `mesh` is expected to store no more
/// than [`MOST_CELLS`]. Told from the area alone, without building: the stored tiles fill a
/// slab around the surface, the band on both sides and, averaged over the directions a surface
/// takes, one and a half tiles more.
fn fitting_cell(mesh: &Mesh, cell_mm: f64, reach_mm: f64) -> f64 {
    let area: f64 = (0..mesh.faces.len())
        .map(|face| {
            let [a, b, c] = mesh.corners(face).map(|corner| corner.as_dvec3());
            (b - a).cross(c - a).length() / 2.0
        })
        .sum();
    let slab_cells = 2.0 * MARGIN_CELLS + 1.5 * f64::from(grid::TILE);
    let cells = |cell: f64| area * (2.0 * reach_mm + slab_cells * cell) / (cell * cell * cell);
    let most = MOST_CELLS as f64;
    let mut cell = cell_mm;
    while cells(cell) > most {
        // The cells fall at least with the square of the cell, so this never passes far.
        cell *= (cells(cell) / most).cbrt().max(1.001);
    }
    cell
}

/// Calls `f` with ranges of `chunk` numbers below `len`, on the workers, and returns what it
/// made in the order of the ranges.
fn par_ranges<R: Send>(
    task: &TaskContext,
    len: usize,
    chunk: usize,
    f: impl Fn(Range<usize>) -> Vec<R> + Sync,
) -> Result<Vec<R>, Cancelled> {
    let starts: Vec<usize> = (0..len).step_by(chunk).collect();
    let parts = task.map_chunks(&starts, 1, |_, start| {
        f(start[0]..(start[0] + chunk).min(len))
    })?;
    Ok(parts.into_iter().flatten().collect())
}
