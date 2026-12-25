// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! A signed distance field on a sparse grid, after the narrow band of Museth, "VDB:
//! High-Resolution Sparse Volumes with Dynamic Topology", 2013: only what the surface comes near
//! is stored, so memory follows the area of the surface and not the volume.

use std::collections::HashMap;

use glam::{IVec2, IVec3, Vec3};

use super::grid::{TILE, VoxelGrid, index_in_tile, tile_of};

/// Values one tile holds.
pub(crate) const TILE_VALUES: usize = (TILE * TILE * TILE) as usize;

/// How a distance is held inside a tile: the band cut into `i16::MAX` steps either way.
///
/// A step is under 4 thousandths of a voxel for every 100 voxels of band, far below what a
/// surface cut from the field resolves, and a tile costs half what the same values as `f32`
/// cost.
pub(crate) type Quantised = i16;

/// What one step of a band of `band_mm` is worth, in millimetres.
pub(crate) fn step_mm(band_mm: f32) -> f32 {
    band_mm / f32::from(Quantised::MAX)
}

/// `value_mm` as a step of the band, clamped to it.
pub(crate) fn encode(value_mm: f32, band_mm: f32) -> Quantised {
    let steps = (value_mm / band_mm).clamp(-1.0, 1.0) * f32::from(Quantised::MAX);
    steps.round() as Quantised
}

/// A signed distance field stored only where it says something: the tiles the surface
/// crosses, plus the runs of tiles that are wholly inside the solid.
///
/// Distances are millimetres, negative inside the surface, and clamped to the band beyond
/// it. Everything the field does not hold is the band's own value with the right sign.
#[derive(Debug, Clone)]
pub struct Sdf {
    grid: VoxelGrid,
    band_mm: f32,
    /// What one quantised step is worth, kept so that reading a value is a multiply
    /// rather than a divide: every lattice point of an extraction goes through it.
    step_mm: f32,
    /// Tiles the band crosses, each 512 quantised values with X running fastest.
    tiles: HashMap<IVec3, Box<[Quantised]>>,
    /// Per tile column, the inclusive ranges of tile Z that are wholly inside the solid.
    solid: HashMap<IVec2, Vec<(i32, i32)>>,
}

impl Sdf {
    pub(crate) fn new(
        grid: VoxelGrid,
        band_mm: f32,
        tiles: HashMap<IVec3, Box<[Quantised]>>,
        solid: HashMap<IVec2, Vec<(i32, i32)>>,
    ) -> Self {
        Self {
            grid,
            band_mm,
            step_mm: step_mm(band_mm),
            tiles,
            solid,
        }
    }

    pub fn grid(&self) -> VoxelGrid {
        self.grid
    }

    /// How far from the surface the field still carries a distance, in millimetres.
    pub fn band_mm(&self) -> f32 {
        self.band_mm
    }

    /// Tiles the surface comes near. What is deep inside is not stored.
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub(crate) fn tile_keys(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.tiles.keys().copied()
    }

    /// Value at a lattice point, in millimetres.
    pub fn value(&self, voxel: IVec3) -> f32 {
        let tile = tile_of(voxel);
        if let Some(values) = self.tiles.get(&tile) {
            return f32::from(values[index_in_tile(voxel)]) * self.step_mm;
        }
        if self.is_solid_tile(tile) {
            -self.band_mm
        } else {
            self.band_mm
        }
    }

    /// The values of the `side`³ lattice points from `low`, a tile's lowest corner, with X
    /// running fastest, into `out`; `side` reaches at most one tile past `low`'s own.
    ///
    /// The same numbers as [`Self::value`] point by point, for eight tile lookups rather
    /// than one per point: an extraction reads every lattice point of the band this way.
    pub(crate) fn block(&self, low: IVec3, side: i32, out: &mut [f32]) {
        let first = tile_of(low);
        let around: [(Option<&[Quantised]>, f32); 8] = std::array::from_fn(|corner| {
            let step = |bit: usize| i32::from(corner & bit != 0);
            let tile = first + IVec3::new(step(1), step(2), step(4));
            let outside = if self.is_solid_tile(tile) {
                -self.band_mm
            } else {
                self.band_mm
            };
            (self.tiles.get(&tile).map(|values| &**values), outside)
        });
        for z in 0..side {
            for y in 0..side {
                for x in 0..side {
                    let voxel = low + IVec3::new(x, y, z);
                    let past = (voxel - first * TILE).div_euclid(IVec3::splat(TILE));
                    let (values, outside) = around[(past.x + 2 * past.y + 4 * past.z) as usize];
                    out[((z * side + y) * side + x) as usize] = values.map_or(outside, |values| {
                        f32::from(values[index_in_tile(voxel)]) * self.step_mm
                    });
                }
            }
        }
    }

    /// Value anywhere, by trilinear interpolation between the eight surrounding lattice
    /// points.
    pub fn sample(&self, point: Vec3) -> f32 {
        let voxel = self.grid.voxel(point);
        let fraction = (point - self.grid.position(voxel)) / self.grid.voxel_mm;

        let mut total = 0.0;
        for corner in 0..8 {
            let step = IVec3::new(corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
            let weight =
                blend(fraction.x, step.x) * blend(fraction.y, step.y) * blend(fraction.z, step.z);
            total += weight * self.value(voxel + step);
        }
        total
    }

    /// Whether a tile the field does not store lies inside the solid.
    fn is_solid_tile(&self, tile: IVec3) -> bool {
        self.solid.get(&column_of(tile)).is_some_and(|runs| {
            runs.iter()
                .any(|(first, last)| tile.z >= *first && tile.z <= *last)
        })
    }
}

/// Tile column a tile stands in, which is what the solid runs are keyed by.
pub(crate) fn column_of(tile: IVec3) -> IVec2 {
    IVec2::new(tile.x, tile.y)
}

/// Works out which whole tiles lie inside the solid, from the tiles the surface crosses.
///
/// A column's solid stretches can only be the gaps between two stored tiles: a surface
/// passing anywhere else would have left a stored tile behind it. So each gap is decided
/// by one question, asked at its lowest tile.
pub(crate) fn gap_runs(
    stored: impl Iterator<Item = IVec3>,
    inside: impl Fn(IVec3) -> bool,
) -> HashMap<IVec2, Vec<(i32, i32)>> {
    let mut columns: HashMap<IVec2, Vec<i32>> = HashMap::new();
    for tile in stored {
        columns.entry(column_of(tile)).or_default().push(tile.z);
    }

    columns
        .into_iter()
        .filter_map(|(column, mut levels)| {
            levels.sort_unstable();
            let runs: Vec<(i32, i32)> = levels
                .windows(2)
                .filter(|pair| pair[1] > pair[0] + 1)
                .filter(|pair| inside(IVec3::new(column.x, column.y, pair[0] + 1)))
                .map(|pair| (pair[0] + 1, pair[1] - 1))
                .collect();
            (!runs.is_empty()).then_some((column, runs))
        })
        .collect()
}

/// Weight of one corner of a cell along one axis.
fn blend(fraction: f32, step: i32) -> f32 {
    if step == 0 { 1.0 - fraction } else { fraction }
}
