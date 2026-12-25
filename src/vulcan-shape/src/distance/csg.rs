// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Booleans of two distance grids on the same lattice.

use std::collections::HashSet;

use glam::IVec3;
use vulcan_task::{Cancelled, TaskContext};

use super::grid::{TILE, VoxelGrid, index_in_tile};
use super::sdf::{Quantised, Sdf, TILE_VALUES, encode, gap_runs};
use super::{DistanceGrid, TILE_PIECE, par_ranges};

impl DistanceGrid {
    /// What lies inside both this grid and `other`, which must have the same cell size. The
    /// reach of the result is the shorter of the two.
    pub fn intersection(
        &self,
        other: &DistanceGrid,
        task: &TaskContext,
    ) -> Result<DistanceGrid, Cancelled> {
        let (left, right) = (&self.sdf, &other.sdf);
        debug_assert!(left.grid() == right.grid());
        let band_mm = left.band_mm().min(right.band_mm());
        let candidates: HashSet<IVec3> = left.tile_keys().chain(right.tile_keys()).collect();
        let candidates: Vec<IVec3> = candidates.into_iter().collect();
        let sdf = assemble(
            left.grid(),
            band_mm,
            &candidates,
            |voxel| left.value(voxel).max(right.value(voxel)),
            task,
        )?;
        Ok(DistanceGrid {
            sdf,
            reach_mm: self.reach_mm.min(other.reach_mm),
        })
    }
}

/// Builds a field out of a function of the lattice, over the tiles worth asking about.
///
/// Tiles the resulting surface misses are dropped and answered by the runs instead, which
/// is what keeps a field derived from another one as sparse as the one it came from.
fn assemble(
    grid: VoxelGrid,
    band_mm: f32,
    candidates: &[IVec3],
    at: impl Fn(IVec3) -> f32 + Sync,
    task: &TaskContext,
) -> Result<Sdf, Cancelled> {
    let clamped = |voxel: IVec3| at(voxel).clamp(-band_mm, band_mm);
    let tiles = par_ranges(task, candidates.len(), TILE_PIECE, |range| {
        candidates[range]
            .iter()
            .filter_map(|&tile| fill_tile(tile, band_mm, &clamped).map(|values| (tile, values)))
            .collect()
    })?;
    let tiles: std::collections::HashMap<_, _> = tiles.into_iter().collect();

    let solid = gap_runs(tiles.keys().copied(), |tile| clamped(tile * TILE) < 0.0);
    Ok(Sdf::new(grid, band_mm, tiles, solid))
}

/// Fills one tile, or answers `None` when the surface misses it.
fn fill_tile(
    tile: IVec3,
    band_mm: f32,
    at: &(impl Fn(IVec3) -> f32 + Sync),
) -> Option<Box<[Quantised]>> {
    let mut values = vec![Quantised::MAX; TILE_VALUES];
    let mut crosses = false;
    let base = tile * TILE;

    for z in 0..TILE {
        for y in 0..TILE {
            for x in 0..TILE {
                let voxel = base + IVec3::new(x, y, z);
                let value = at(voxel);
                crosses |= value.abs() < band_mm;
                values[index_in_tile(voxel)] = encode(value, band_mm);
            }
        }
    }

    crosses.then(|| values.into_boxed_slice())
}
