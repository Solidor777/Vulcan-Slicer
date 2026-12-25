// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The voxel lattice and the tiles it is stored in.

use glam::{IVec3, Vec3};

/// Voxels along one side of a tile.
///
/// Eight is 512 values, two kilobytes of `f32`: small enough that a tile the band only
/// clips costs little, large enough that the map holding them stays short.
pub const TILE: i32 = 8;

/// How coarse the voxel lattice is. Voxel `(0, 0, 0)` is the origin of the space the mesh
/// is in, so two fields of the same spacing share a lattice whatever they are fields of,
/// and can be combined without resampling either.
///
/// A voxel is a lattice point, not a box: `position` gives the point a value belongs to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoxelGrid {
    /// Lattice spacing in millimetres.
    pub voxel_mm: f32,
}

impl VoxelGrid {
    pub fn new(voxel_mm: f32) -> Self {
        Self { voxel_mm }
    }

    pub fn position(&self, voxel: IVec3) -> Vec3 {
        voxel.as_vec3() * self.voxel_mm
    }

    /// Lattice point at or below `point` on every axis.
    ///
    /// The nudge is a ten-thousandth of a voxel, which puts a point that landed a rounding
    /// error below its own lattice point back on it without moving any real boundary.
    pub fn voxel(&self, point: Vec3) -> IVec3 {
        let local = point / self.voxel_mm + Vec3::splat(1e-4);
        IVec3::new(
            local.x.floor() as i32,
            local.y.floor() as i32,
            local.z.floor() as i32,
        )
    }

    /// Half the diagonal of one tile, which is how far a tile's furthest voxel can be from
    /// its centre.
    pub fn tile_radius(&self) -> f32 {
        (TILE - 1) as f32 * self.voxel_mm * f32::sqrt(3.0) / 2.0
    }

    pub fn tile_center(&self, tile: IVec3) -> Vec3 {
        self.position(tile * TILE) + Vec3::splat((TILE - 1) as f32 * self.voxel_mm / 2.0)
    }
}

/// Tile a voxel belongs to. Negative coordinates round down, so tiles tile space evenly.
pub fn tile_of(voxel: IVec3) -> IVec3 {
    IVec3::new(
        voxel.x.div_euclid(TILE),
        voxel.y.div_euclid(TILE),
        voxel.z.div_euclid(TILE),
    )
}

/// Index of `voxel` inside its own tile's 512 values, X fastest.
pub fn index_in_tile(voxel: IVec3) -> usize {
    let local = IVec3::new(
        voxel.x.rem_euclid(TILE),
        voxel.y.rem_euclid(TILE),
        voxel.z.rem_euclid(TILE),
    );
    ((local.z * TILE + local.y) * TILE + local.x) as usize
}
