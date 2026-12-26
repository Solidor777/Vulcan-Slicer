// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Seeding the grid: the face nearest every voxel next to the surface, and the point of a
//! triangle nearest a point.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use glam::{DVec3, IVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Cancelled, TaskContext};

use super::grid::{TILE, VoxelGrid, index_in_tile, tile_of};
use super::par_ranges;
use super::sdf::TILE_VALUES;

/// The faces one piece of a parallel loop takes. Each piece keeps a count of the tiles it
/// reaches, small beside the seed itself at this size.
const FACE_PIECE: usize = 65_536;

/// The tiles one piece of a parallel loop seeds.
const TILE_PIECE: usize = 16;

/// Where a mesh comes nearest to a point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ClosestPoint {
    /// The point on the surface.
    pub(crate) point: Vec3,
    /// Millimetres from the point asked about, unsigned.
    pub(crate) distance: f32,
    pub(crate) face: usize,
}

/// The three corners of one face.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Triangle {
    pub(crate) a: Vec3,
    pub(crate) b: Vec3,
    pub(crate) c: Vec3,
}

impl Triangle {
    /// The normal by the order of the corners, its length twice the area in mm².
    pub(crate) fn normal_unnormalized(&self) -> Vec3 {
        (self.b - self.a).cross(self.c - self.a)
    }
}

pub(crate) fn triangle(mesh: &Mesh, face: usize) -> Triangle {
    let [a, b, c] = mesh.corners(face);
    Triangle { a, b, c }
}

/// The nearest-point searches of one mesh, through its [`SurfaceTree`].
pub(crate) struct Surface<'a> {
    pub(crate) mesh: &'a Mesh,
    tree: SurfaceTree,
}

impl<'a> Surface<'a> {
    pub(crate) fn new(mesh: &'a Mesh, task: &TaskContext) -> Result<Surface<'a>, Cancelled> {
        Ok(Surface {
            mesh,
            tree: SurfaceTree::new(mesh, task)?,
        })
    }

    /// The nearest point of the mesh to `point`.
    pub(crate) fn closest(&self, point: Vec3) -> Option<ClosestPoint> {
        self.closest_within(point, f32::INFINITY)
    }

    /// The nearest point to `point` at most `within_mm` away, which bounds the search.
    pub(crate) fn closest_within(&self, point: Vec3, within_mm: f32) -> Option<ClosestPoint> {
        let hit = self.tree.nearest(
            self.mesh,
            point.as_dvec3(),
            f64::from(within_mm),
            None,
            None,
        )?;
        Some(ClosestPoint {
            point: hit.at.as_vec3(),
            distance: hit.distance_mm as f32,
            face: hit.face as usize,
        })
    }

    /// Puts into `found` the faces within `radius_mm` of `centre`.
    pub(crate) fn faces_within(&self, centre: Vec3, radius_mm: f32, found: &mut Vec<u32>) {
        let centre: DVec3 = centre.as_dvec3();
        self.tree
            .faces_within(self.mesh, centre, f64::from(radius_mm), found);
    }
}

/// Nearest point of `triangle` to `point`, by the Voronoi region test of Ericson, *Real-Time
/// Collision Detection*, 2004, section 5.1.5: exact, with no iteration. The sweep asks this
/// of the faces it carries, without a search tree.
fn point_triangle(point: Vec3, triangle: &Triangle) -> Vec3 {
    let (a, b, c) = (triangle.a, triangle.b, triangle.c);
    let ab = b - a;
    let ac = c - a;

    let to_a = point - a;
    let d1 = ab.dot(to_a);
    let d2 = ac.dot(to_a);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }

    let to_b = point - b;
    let d3 = ab.dot(to_b);
    let d4 = ac.dot(to_b);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }

    let to_c = point - c;
    let d5 = ab.dot(to_c);
    let d6 = ac.dot(to_c);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }

    let along_ab = d1 * d4 - d3 * d2;
    if along_ab <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }

    let along_ac = d5 * d2 - d1 * d6;
    if along_ac <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }

    let along_bc = d3 * d6 - d5 * d4;
    if along_bc <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }

    // A face with no area has no interior to project onto, and the three region tests
    // above can all miss on one. The scattered faces include such ones, so this has to hold.
    let total = along_ab + along_ac + along_bc;
    if total <= 0.0 {
        return [a, b, c]
            .into_iter()
            .min_by(|p, q| {
                (*p - point)
                    .length_squared()
                    .total_cmp(&(*q - point).length_squared())
            })
            .unwrap_or(a);
    }

    let inverse = 1.0 / total;
    a + ab * (along_ac * inverse) + ac * (along_ab * inverse)
}

/// How far past the mesh the exact seed reaches, in voxels.
///
/// The seed has to be a shell no path can cross unseen, since it is what gives the sweep
/// its side: one and a half voxels is past the half-diagonal of the cube the surface cuts.
pub(crate) const SEED_VOXELS: f32 = 1.5;

/// The face nearest a voxel.
///
/// Neither the distance nor the side is carried with it. The distance is a
/// `point_triangle` away, and a shell of a hundred million voxels cannot afford four more
/// bytes of each; the side cannot be carried at all, because both sides of a face are
/// upstream of some voxel and the sweep has no way to tell one from the other. It is
/// worked out from the face where the values are written, and nowhere else.
pub(crate) type Nearest = u32;

/// A voxel no face has been found for yet.
pub(crate) const UNSET: Nearest = u32::MAX;

/// The mesh's faces as triangles, so that reading one is a line of cache rather than
/// three lookups into a vertex list the size of the model.
///
/// The sweep asks for a face's corners billions of times over, in an order that follows
/// the lattice and not the mesh; indexing the vertices there is most of a build.
pub(crate) struct Faces(Vec<Triangle>);

impl Faces {
    pub(crate) fn of(mesh: &Mesh, task: &TaskContext) -> Result<Self, Cancelled> {
        par_ranges(task, mesh.faces.len(), FACE_PIECE, |faces| {
            faces.map(|face| triangle(mesh, face)).collect()
        })
        .map(Self)
    }

    pub(crate) fn get(&self, face: usize) -> Option<&Triangle> {
        self.0.get(face)
    }

    /// How far `point` is from the face `carried` names, or `None` when it names none.
    pub(crate) fn distance(&self, carried: Nearest, point: Vec3) -> Option<f32> {
        Some(self.closest(carried, point)?.distance)
    }

    /// The nearest point of the face `carried` names, or `None` when it names none.
    pub(crate) fn closest(&self, carried: Nearest, point: Vec3) -> Option<ClosestPoint> {
        if carried == UNSET {
            return None;
        }
        let triangle = self.0.get(carried as usize)?;
        let on_face = point_triangle(point, triangle);
        Some(ClosestPoint {
            point: on_face,
            distance: (on_face - point).length(),
            face: carried as usize,
        })
    }

    /// The mean area of the faces, mm², summed in face order so it is the same every run.
    pub(crate) fn mean_area_mm2(&self) -> f32 {
        if self.0.is_empty() {
            return 0.0;
        }
        let total: f64 = self
            .0
            .iter()
            .map(|triangle| f64::from(triangle.normal_unnormalized().length()) / 2.0)
            .sum();
        (total / self.0.len() as f64) as f32
    }
}

/// The face nearest every voxel within [`SEED_VOXELS`] of the mesh, tile by tile.
///
/// Scattered from the faces rather than gathered per voxel: a face is measured against the
/// voxels its own bounds reach and no others, so the work follows the surface rather than
/// the volume around it.
pub(crate) fn seeds(
    mesh: &Mesh,
    faces: &Faces,
    grid: VoxelGrid,
    task: &TaskContext,
) -> Result<HashMap<IVec3, Box<[Nearest]>>, Cancelled> {
    let reach_mm = SEED_VOXELS * grid.voxel_mm;
    let touched = Touched::of(mesh, grid, reach_mm, task)?;
    let seeded = par_ranges(task, touched.tiles.len(), TILE_PIECE, |tiles| {
        tiles
            .map(|at| {
                let tile = touched.tiles[at];
                (
                    tile,
                    seed_tile(faces, grid, reach_mm, tile, touched.faces_of(at)),
                )
            })
            .collect()
    })?;
    Ok(seeded.into_iter().collect())
}

/// The faces whose bounds grown by the reach come to each tile, as one list per tile laid
/// end to end, every list in face order.
///
/// Counted first and laid out after rather than gathered as (tile, face) pairs: a face
/// reaches about three tiles, and at millions of faces the pairs and the growth of the
/// vectors holding them were the peak of a whole field build.
struct Touched {
    /// The tiles, Z slowest, so the seed is built in the same order on every run.
    tiles: Vec<IVec3>,
    /// Where each tile's faces start in `faces`, with the end of the last one after it.
    starts: Vec<usize>,
    /// Written from several threads, each slot by one, and only read after.
    faces: Vec<AtomicU32>,
}

impl Touched {
    /// Each run of faces counts its own tiles and then writes its faces where the runs
    /// before it end, so every list comes out in face order whichever thread wrote it.
    fn of(
        mesh: &Mesh,
        grid: VoxelGrid,
        reach_mm: f32,
        task: &TaskContext,
    ) -> Result<Self, Cancelled> {
        let reached = |face: usize| reached(mesh, face, grid, reach_mm);
        let len = mesh.faces.len();
        let runs: Vec<Range<usize>> = (0..len)
            .step_by(FACE_PIECE)
            .map(|first| first..(first + FACE_PIECE).min(len))
            .collect();
        let counts: Vec<HashMap<IVec3, usize>> = task.map_chunks(&runs, 1, |_, run| {
            let mut counts = HashMap::<IVec3, usize>::new();
            for tile in run[0].clone().flat_map(reached) {
                *counts.entry(tile).or_default() += 1;
            }
            counts
        })?;

        let (tiles, starts, cursors) = laid_out(&counts);
        let faces: Vec<AtomicU32> = (0..starts[tiles.len()])
            .map(|_| AtomicU32::new(0))
            .collect();
        let mut writes: Vec<_> = runs.into_iter().zip(cursors).collect();
        task.for_chunks_mut(&mut writes, 1, |_, write| {
            let (run, cursor) = &mut write[0];
            for face in run.clone() {
                for tile in reached(face) {
                    if let Some(at) = cursor.get_mut(&tile) {
                        faces[*at].store(face as u32, Relaxed);
                        *at += 1;
                    }
                }
            }
        })?;
        Ok(Self {
            tiles,
            starts,
            faces,
        })
    }

    fn faces_of(&self, at: usize) -> &[AtomicU32] {
        &self.faces[self.starts[at]..self.starts[at + 1]]
    }
}

/// The tiles every run's `counts` name, Z slowest, where each tile's list starts, and for
/// each run where its first face goes in each of its tiles.
fn laid_out(
    counts: &[HashMap<IVec3, usize>],
) -> (Vec<IVec3>, Vec<usize>, Vec<HashMap<IVec3, usize>>) {
    let mut tiles: Vec<IVec3> = counts.iter().flat_map(HashMap::keys).copied().collect();
    tiles.sort_unstable_by_key(|tile| (tile.z, tile.y, tile.x));
    tiles.dedup();

    let mut total: HashMap<IVec3, usize> = HashMap::default();
    for (tile, count) in counts.iter().flatten() {
        *total.entry(*tile).or_default() += count;
    }
    let mut starts = Vec::with_capacity(tiles.len() + 1);
    let mut next: HashMap<IVec3, usize> = HashMap::default();
    let mut end = 0;
    for tile in &tiles {
        starts.push(end);
        next.insert(*tile, end);
        end += total[tile];
    }
    starts.push(end);

    let cursors = counts
        .iter()
        .map(|counts| {
            counts
                .iter()
                .map(|(tile, count)| {
                    let at = next.get_mut(tile).map_or(0, |at| {
                        *at += count;
                        *at - count
                    });
                    (*tile, at)
                })
                .collect()
        })
        .collect();
    (tiles, starts, cursors)
}

/// The tiles `face`'s bounds grown by `reach_mm` come to.
fn reached(
    mesh: &Mesh,
    face: usize,
    grid: VoxelGrid,
    reach_mm: f32,
) -> impl Iterator<Item = IVec3> {
    let reach = Vec3::splat(reach_mm);
    let triangle = triangle(mesh, face);
    let low = triangle.a.min(triangle.b).min(triangle.c) - reach;
    let high = triangle.a.max(triangle.b).max(triangle.c) + reach;
    let (first, last) = (tile_of(grid.voxel(low)), tile_of(grid.voxel(high)));
    (first.z..=last.z).flat_map(move |z| {
        (first.y..=last.y).flat_map(move |y| (first.x..=last.x).map(move |x| IVec3::new(x, y, z)))
    })
}

/// One tile's seed, from the faces whose bounds reach into it.
fn seed_tile(
    faces: &Faces,
    grid: VoxelGrid,
    reach_mm: f32,
    tile: IVec3,
    touching: &[AtomicU32],
) -> Box<[Nearest]> {
    let base = tile * TILE;
    let mut nearest = vec![UNSET; TILE_VALUES];
    let mut best = vec![reach_mm * reach_mm; TILE_VALUES];

    for face in touching {
        let face = face.load(Relaxed);
        let Some(triangle) = faces.get(face as usize) else {
            continue;
        };
        let reach = Vec3::splat(reach_mm);
        let low = grid
            .voxel(triangle.a.min(triangle.b).min(triangle.c) - reach)
            .max(base);
        let high = grid
            .voxel(triangle.a.max(triangle.b).max(triangle.c) + reach)
            .min(base + IVec3::splat(TILE - 1));

        for z in low.z..=high.z {
            for y in low.y..=high.y {
                for x in low.x..=high.x {
                    let voxel = IVec3::new(x, y, z);
                    let point = grid.position(voxel);
                    let found = point_triangle(point, triangle);
                    let squared = (found - point).length_squared();
                    let slot = index_in_tile(voxel);
                    // Past the reach the list is not complete, so the winner there would
                    // not be the nearest face and the sweep would carry it outward.
                    if squared < best[slot] {
                        best[slot] = squared;
                        nearest[slot] = face;
                    }
                }
            }
        }
    }

    nearest.into_boxed_slice()
}
