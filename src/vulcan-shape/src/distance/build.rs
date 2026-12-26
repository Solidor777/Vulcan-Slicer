// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! From a mesh to the field: which tiles the band crosses and on which side they lie, then the
//! seed, the carry and the refining of the stored tiles.

use std::collections::{HashMap, HashSet};

use glam::{IVec2, IVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_task::{Cancelled, TaskContext};

use super::grid::{TILE, VoxelGrid, tile_of};
use super::scatter::{ClosestPoint, Faces, Surface, seeds};
use super::sdf::{Sdf, gap_runs};
use super::shells::outer_shells;
use super::sign::Signer;
use super::sweep;
use super::{DISTANCE, TILE_PIECE, par_ranges};

/// The faces one piece of a parallel loop takes.
const FACE_PIECE: usize = 4096;

/// The field of the solid the shells of `mesh` enclose together, on a lattice of `cell_mm`,
/// with a distance up to `band_mm` on both sides of its surface. The band is at least a cell
/// wide, or the surface could pass between two lattice points without either noticing. A lattice
/// point nearer the surface than `exact_from_mm` is only told to be that near: its value is
/// neither its distance nor, for certain, on its side.
///
/// Only the tiles the band crosses are filled; what is deep inside is kept as runs of whole
/// tiles.
pub(crate) fn build(
    mesh: &Mesh,
    cell_mm: f32,
    (exact_from_mm, band_mm): (f32, f32),
    task: &TaskContext,
) -> Result<Sdf, Cancelled> {
    let grid = VoxelGrid::new(cell_mm);
    let prepared = {
        vulcan_prof::scope!(DISTANCE, "shape.distance.prepare");
        outer_shells(mesh, task)?
    };
    let bounding = prepared.surface.as_ref().unwrap_or(mesh);
    let (surface, signer) = {
        vulcan_prof::scope!(DISTANCE, "shape.distance.prepare");
        let surface = Surface::new(bounding, task)?;
        let signer = match &prepared.winding {
            Some(winding) => Signer::of_shells((mesh, winding)),
            None => Signer::new(bounding, task)?,
        };
        (surface, signer)
    };

    let walked = {
        vulcan_prof::scope!(DISTANCE, "shape.distance.walk");
        let candidates = candidate_tiles(bounding, grid, band_mm, task)?;
        let span = (exact_from_mm, band_mm);
        walk(&surface, &signer, grid, span, candidates, task)?
    };

    let (faces, seeded) = {
        vulcan_prof::scope!(DISTANCE, "shape.distance.seed");
        let faces = Faces::of(bounding, task)?;
        let seeded = seeds(bounding, &faces, sweep::carrier_grid(grid), task)?;
        (faces, seeded)
    };

    let band = sweep::Band {
        surface: &surface,
        signer: &signer,
        grid,
        band_mm,
        exact_from_mm,
    };
    let tiles = sweep::fill(&band, &faces, walked.rings, &walked.found, &seeded, task)?;

    let solid = solid_runs(
        tiles.keys().copied(),
        &walked.sides,
        &surface,
        &signer,
        grid,
    );
    Ok(Sdf::new(grid, band_mm, tiles, solid))
}

/// The runs of whole tiles inside the solid between the `stored` ones of each column, each on
/// the side the walk gave its lowest tile: no second question to part it from its neighbours.
fn solid_runs(
    stored: impl Iterator<Item = IVec3>,
    sides: &HashMap<IVec3, f32>,
    surface: &Surface<'_>,
    signer: &Signer<'_>,
    grid: VoxelGrid,
) -> HashMap<IVec2, Vec<(i32, i32)>> {
    gap_runs(stored, |tile| {
        sides.get(&tile).map_or_else(
            || {
                let point = grid.tile_center(tile);
                surface
                    .closest(point)
                    .is_some_and(|found| signed(signer, surface.mesh, point, &found) < 0.0)
            },
            |distance| *distance < 0.0,
        )
    })
}

/// Every tile a face's bounds reach across `reach_mm`, sorted. A tile nothing comes that near
/// holds nothing worth storing.
fn candidate_tiles(
    mesh: &Mesh,
    grid: VoxelGrid,
    reach_mm: f32,
    task: &TaskContext,
) -> Result<Vec<IVec3>, Cancelled> {
    let reach = Vec3::splat(reach_mm);
    let mut tiles = par_ranges(task, mesh.faces.len(), FACE_PIECE, |faces| {
        let mut tiles = HashSet::new();
        for face in faces {
            let [a, b, c] = mesh.corners(face);
            let first = tile_of(grid.voxel(a.min(b).min(c) - reach));
            let last = tile_of(grid.voxel(a.max(b).max(c) + reach));
            for z in first.z..=last.z {
                for y in first.y..=last.y {
                    for x in first.x..=last.x {
                        tiles.insert(IVec3::new(x, y, z));
                    }
                }
            }
        }
        tiles.into_iter().collect()
    })?;
    tiles.sort_unstable_by_key(|tile| (tile.z, tile.y, tile.x));
    tiles.dedup();
    Ok(tiles)
}

/// What [`walk`] found: its rings, the tiles worth filling with the signed distance at their
/// centres, and that distance at the centre of every tile it measured.
struct Walked {
    rings: Vec<Vec<IVec3>>,
    found: Vec<(IVec3, f32)>,
    sides: HashMap<IVec3, f32>,
}

/// Walks outward from the `candidates` through the tiles the band crosses.
///
/// Taking every tile within the band of a face's bounds misses none, but the walk follows the
/// distance instead of the bounds: a tile is stepped through only while it is near enough the
/// mesh to be filled. The tiles come back as the rings the walk found them in, because that is
/// the order the sweep has to take them in: every tile of a ring has a neighbour in the ring
/// before it.
fn walk(
    surface: &Surface<'_>,
    signer: &Signer<'_>,
    grid: VoxelGrid,
    (exact_from_mm, band_mm): (f32, f32),
    candidates: Vec<IVec3>,
    task: &TaskContext,
) -> Result<Walked, Cancelled> {
    let edge_mm = band_mm + grid.tile_radius();
    // No surface lies nearer a centre than its distance, so a neighbour whose centre is
    // closer to it than that is on the same side and needs no question of its own.
    let step_mm = f32::sqrt(3.0) * (TILE as f32 * grid.voxel_mm);

    let mut visited: HashSet<IVec3> = candidates.iter().copied().collect();
    let mut frontier: Vec<(IVec3, Option<bool>)> =
        candidates.into_iter().map(|tile| (tile, None)).collect();
    let mut rings: Vec<Vec<IVec3>> = Vec::new();
    let mut found: Vec<(IVec3, f32)> = Vec::new();
    let mut sides: HashMap<IVec3, f32> = HashMap::new();

    while !frontier.is_empty() {
        let measured: Vec<(IVec3, f32)> = par_ranges(task, frontier.len(), TILE_PIECE, |range| {
            frontier[range]
                .iter()
                .filter_map(|&(tile, inherited)| {
                    let center = grid.tile_center(tile);
                    let found = surface.closest(center)?;
                    // A tile that may be stored asks its own side: an inherited one carries
                    // a single wrong answer on through every tile the walk reaches from it.
                    let stored = found.distance <= edge_mm;
                    // A tile all of which is too near to matter is never asked its side.
                    let unasked = found.distance + grid.tile_radius() < exact_from_mm;
                    let inside = !unasked
                        && inherited
                            .filter(|_| !stored)
                            .unwrap_or_else(|| signer.is_inside(surface.mesh, center, &found));
                    let distance = if inside {
                        -found.distance
                    } else {
                        found.distance
                    };
                    Some((tile, distance))
                })
                .collect()
        })?;

        frontier = Vec::new();
        rings.push(measured.iter().map(|(tile, _)| *tile).collect());
        for (tile, distance) in measured {
            sides.insert(tile, distance);
            if distance.abs() > edge_mm {
                continue;
            }
            found.push((tile, distance));
            let inherited = (distance.abs() > step_mm).then_some(distance < 0.0);
            for step in neighbours(tile) {
                if visited.insert(step) {
                    frontier.push((step, inherited));
                }
            }
        }
    }
    Ok(Walked {
        rings,
        found,
        sides,
    })
}

/// The twenty-six tiles touching one, so the walk crosses a corner as well as a face.
fn neighbours(tile: IVec3) -> impl Iterator<Item = IVec3> {
    (-1..=1).flat_map(move |z| {
        (-1..=1).flat_map(move |y| {
            (-1..=1)
                .filter(move |x| *x != 0 || y != 0 || z != 0)
                .map(move |x| tile + IVec3::new(x, y, z))
        })
    })
}

/// The distance to the mesh, made negative on the inside of it.
fn signed(signer: &Signer, mesh: &Mesh, point: Vec3, found: &ClosestPoint) -> f32 {
    if signer.is_inside(mesh, point, found) {
        -found.distance
    } else {
        found.distance
    }
}
