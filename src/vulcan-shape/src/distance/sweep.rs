// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Carrying the nearest face from the seed across the band.

use std::collections::{HashMap, HashSet};

use glam::{IVec3, Vec3};
use vulcan_task::{Cancelled, TaskContext};

use super::grid::{TILE, VoxelGrid, index_in_tile};
use super::scatter::{ClosestPoint, Faces, Nearest, Surface, UNSET};
use super::sdf::{Quantised, TILE_VALUES};
use super::sign::Signer;
use super::{DISTANCE, TILE_PIECE, par_ranges};

mod settle;
mod values;
use settle::{SHARED_AREA_VOXELS, refine, settle, swept_tile};
use values::{at, tile_values, tile_voxels};

/// Voxels along one side of the block a tile is swept in: its own, plus the one row of
/// neighbours a step can come from.
const SIDE: i32 = TILE + 2;
const BLOCK_VALUES: usize = (SIDE * SIDE * SIDE) as usize;

/// How much coarser the lattice that carries a nearest face across the band is.
///
/// The stored band stands far off the mesh, so something has to cross it; crossing it on the
/// stored lattice means paying for its volume at the band's resolution, which is most of a
/// build. Two is eight times less of it, and near enough that the block a stored tile refines
/// still holds a hundred faces to choose between.
const CARRY: i32 = 2;

/// What one tile of the sweep carries: the nearest face of each of its voxels.
pub(crate) type Work = Box<[Nearest]>;

/// What a stored tile is refined to: the nearest point of each voxel, measured once.
pub(crate) type Refined = Box<[Option<ClosestPoint>]>;

/// One tile out of a ring, or nothing when the sweep had not reached anything around it.
type Carried = (IVec3, Option<Work>);

/// What is measured: the surface, the side of it a point is on, and the lattice and band the
/// distances are stored in.
pub(crate) struct Band<'a> {
    pub(crate) surface: &'a Surface<'a>,
    pub(crate) signer: &'a Signer<'a>,
    pub(crate) grid: VoxelGrid,
    /// How far from the surface a distance is stored, millimetres.
    pub(crate) band_mm: f32,
    /// How near the surface a lattice point is only told to be near it, millimetres.
    pub(crate) exact_from_mm: f32,
}

/// Carries the seed across the band on the coarse lattice, then refines the tiles the band
/// crosses on the stored one.
///
/// Nothing is measured at the stored resolution on the way: the carrier hands each stored
/// tile a block of candidate faces, and eight passes over that block pick the nearest of
/// them for every voxel. This is the fast sweeping of Zhao, "A fast sweeping method for
/// Eikonal equations", 2005, carrying the nearest face rather than a distance, which keeps
/// every value exact to its face.
///
/// `rings` are the tiles of the band, each with a neighbour in the ring before it, `wanted`
/// the tiles to store with the signed distance at their centres, and `seeds` the carrier
/// tiles next to the mesh.
pub(crate) fn fill(
    band: &Band<'_>,
    faces: &Faces,
    rings: Vec<Vec<IVec3>>,
    wanted: &[(IVec3, f32)],
    seeds: &HashMap<IVec3, Work>,
    task: &TaskContext,
) -> Result<HashMap<IVec3, Box<[Quantised]>>, Cancelled> {
    let &Band {
        surface,
        grid,
        band_mm,
        exact_from_mm,
        ..
    } = band;
    let coarse = carrier_grid(grid);
    let carrier = carry(faces, surface, coarse, coarsened(rings), seeds, task)?;

    // A stored tile reads the carrier and nothing else, so there is no order between them.
    vulcan_prof::scope!(DISTANCE, "shape.distance.refine");
    let shared = faces.mean_area_mm2() >= SHARED_AREA_VOXELS * grid.voxel_mm * grid.voxel_mm;
    let tiles = par_ranges(task, wanted.len(), TILE_PIECE, |range| {
        wanted[range]
            .iter()
            .filter_map(|&(tile, centre_mm)| {
                // No voxel of the tile is far enough off to matter.
                if centre_mm.abs() + grid.tile_radius() < exact_from_mm {
                    return Some((tile, vec![Quantised::MAX; TILE_VALUES].into_boxed_slice()));
                }
                let span = (exact_from_mm, band_mm);
                let work = refine(faces, surface, (grid, shared), &carrier, tile, span);
                let values = tile_values(band, (tile, centre_mm), &work)?;
                Some((tile, values))
            })
            .collect()
    })?;
    Ok(tiles.into_iter().collect())
}

/// The lattice a field of `grid` carries its nearest faces across the band on.
pub(crate) fn carrier_grid(grid: VoxelGrid) -> VoxelGrid {
    VoxelGrid::new(grid.voxel_mm * CARRY as f32)
}

/// The walk's rings on the carrier's own tiles, each in the earliest ring a tile it covers
/// appeared in.
fn coarsened(rings: Vec<Vec<IVec3>>) -> Vec<Vec<IVec3>> {
    let mut seen: HashSet<IVec3> = HashSet::new();
    rings
        .into_iter()
        .map(|ring| {
            ring.into_iter()
                .map(|tile| tile.div_euclid(IVec3::splat(CARRY)))
                .filter(|tile| seen.insert(*tile))
                .collect()
        })
        .collect()
}

/// The coarse field of nearest faces over the whole shell, ring by ring and then in rounds, a
/// tile swept once a tile beside it carries a face.
fn carry(
    faces: &Faces,
    surface: &Surface<'_>,
    coarse: VoxelGrid,
    rings: Vec<Vec<IVec3>>,
    seeds: &HashMap<IVec3, Work>,
    task: &TaskContext,
) -> Result<HashMap<IVec3, Work>, Cancelled> {
    vulcan_prof::scope!(DISTANCE, "shape.distance.carry");
    let mut carrier: HashMap<IVec3, Work> = HashMap::new();
    let mut deferred: Vec<IVec3> = Vec::new();

    let mut rings = rings.into_iter();
    let mut filled = true;
    loop {
        // A tile is swept from a neighbour that carries something, and one ring can hold
        // most of the band: what it leaves over is swept again until a round fills nothing.
        let mut ring = match rings.next() {
            Some(ring) => ring,
            None if filled && !deferred.is_empty() => Vec::new(),
            None => break,
        };
        ring.append(&mut deferred);
        let swept: Vec<Carried> = par_ranges(task, ring.len(), TILE_PIECE, |range| {
            ring[range]
                .iter()
                .map(|tile| {
                    let look = |at: IVec3| {
                        carrier
                            .get(&at)
                            .or_else(|| seeds.get(&at))
                            .map(|work| &work[..])
                    };
                    (*tile, swept_tile(faces, surface, coarse, *tile, &look))
                })
                .collect()
        })?;

        filled = false;
        for (tile, work) in swept {
            match work {
                Some(work) => {
                    carrier.insert(tile, work);
                    filled = true;
                }
                None => deferred.push(tile),
            }
        }
    }

    settle(faces, surface, coarse, &mut carrier, seeds, task)?;
    Ok(carrier)
}

/// Every carrier cell of a tile, as an offset in carrier voxels from its lowest.
fn cells() -> impl Iterator<Item = IVec3> {
    let side = TILE / CARRY;
    (0..side)
        .flat_map(move |z| (0..side).flat_map(move |y| (0..side).map(move |x| IVec3::new(x, y, z))))
}

/// Every voxel of one carrier cell, as an offset from its lowest.
fn cell_voxels() -> impl Iterator<Item = IVec3> {
    (0..CARRY).flat_map(move |z| {
        (0..CARRY).flat_map(move |y| (0..CARRY).map(move |x| IVec3::new(x, y, z)))
    })
}

/// Marches one block over and reads its own tile back out of it, asking the search tree for
/// whatever the march never reached.
fn swept_block(
    faces: &Faces,
    surface: &Surface<'_>,
    grid: VoxelGrid,
    base: IVec3,
    mut near: Vec<Nearest>,
) -> Work {
    let mut best = vec![f32::INFINITY; BLOCK_VALUES];
    measure(faces, grid, base, &near, &mut best);

    for octant in 0..8 {
        let step = IVec3::new(
            1 - 2 * (octant & 1),
            1 - 2 * ((octant >> 1) & 1),
            1 - 2 * ((octant >> 2) & 1),
        );
        march(faces, grid, base, step, &mut near, &mut best);
    }

    let mut work = vec![UNSET; TILE_VALUES];
    for local in tile_voxels() {
        let carried = near[at(local + IVec3::ONE)];
        work[index_in_tile(base + local)] = if carried == UNSET {
            searched(surface, grid.position(base + local))
        } else {
            carried
        };
    }
    work.into_boxed_slice()
}

/// Copies what the twenty-seven tiles around a block already carry into it.
fn gather<'a>(
    near: &mut [Nearest],
    base: IVec3,
    look: &impl Fn(IVec3) -> Option<&'a [Nearest]>,
    tile: IVec3,
) {
    for offset in 0..27 {
        let side = IVec3::new(offset % 3 - 1, (offset / 3) % 3 - 1, offset / 9 - 1);
        let Some(source) = look(tile + side) else {
            continue;
        };
        let (low, high) = block_span(side);
        for z in low.z..=high.z {
            for y in low.y..=high.y {
                for x in low.x..=high.x {
                    let local = IVec3::new(x, y, z);
                    near[at(local)] = source[index_in_tile(base + local - IVec3::ONE)];
                }
            }
        }
    }
}

/// Which corner of a block the neighbour at `side` supplies, both ends inclusive.
fn block_span(side: IVec3) -> (IVec3, IVec3) {
    let along = |side: i32| match side {
        -1 => (0, 0),
        0 => (1, TILE),
        _ => (SIDE - 1, SIDE - 1),
    };
    let (x, y, z) = (along(side.x), along(side.y), along(side.z));
    (IVec3::new(x.0, y.0, z.0), IVec3::new(x.1, y.1, z.1))
}

/// The distance from every block voxel to the face it came in carrying.
fn measure(faces: &Faces, grid: VoxelGrid, base: IVec3, near: &[Nearest], best: &mut [f32]) {
    for z in 0..SIDE {
        for y in 0..SIDE {
            for x in 0..SIDE {
                let local = IVec3::new(x, y, z);
                let slot = at(local);
                if near[slot] == UNSET {
                    continue;
                }
                let point = grid.position(base + local - IVec3::ONE);
                best[slot] = faces.distance(near[slot], point).unwrap_or(f32::INFINITY);
            }
        }
    }
}

/// One of the eight passes: every voxel takes whichever face carried by the seven voxels
/// upstream of it stands nearest to it, which is Zhao's sweep carrying a nearest face
/// rather than a value. Seven and not three, or a face waiting in a corner of the block
/// could never step into it.
fn march(
    faces: &Faces,
    grid: VoxelGrid,
    base: IVec3,
    step: IVec3,
    near: &mut [Nearest],
    best: &mut [f32],
) {
    let along = |sign: i32, index: i32| if sign > 0 { 1 + index } else { TILE - index };

    for third in 0..TILE {
        for second in 0..TILE {
            for first in 0..TILE {
                let local = IVec3::new(
                    along(step.x, first),
                    along(step.y, second),
                    along(step.z, third),
                );
                let slot = at(local);
                let point = grid.position(base + local - IVec3::ONE);
                for corner in 1..8 {
                    let mut back = IVec3::ZERO;
                    for axis in 0..3 {
                        if corner & (1 << axis) != 0 {
                            back[axis] = -step[axis];
                        }
                    }
                    let carried = near[at(local + back)];
                    // A neighbour standing on the face this voxel already carries has
                    // nothing to say, and past the first pass most of them do.
                    if carried == near[slot] {
                        continue;
                    }
                    let Some(distance) = faces.distance(carried, point) else {
                        continue;
                    };
                    if distance < best[slot] {
                        best[slot] = distance;
                        near[slot] = carried;
                    }
                }
            }
        }
    }
}

/// The nearest face of a voxel the sweep never reached, found the slow way.
///
/// A voxel with neither a carrier nor a swept neighbour is the sweep's own blind spot: it
/// costs a search of the tree rather than a wrong answer.
fn searched(surface: &Surface<'_>, point: Vec3) -> Nearest {
    surface
        .closest(point)
        .map_or(UNSET, |found| found.face as Nearest)
}
