// SPDX-License-Identifier: AGPL-3.0-only
//! Drawing the whole surface of a model anew from what is inside and what is outside.
//!
//! The model goes into a [`DistanceGrid`] and its surface comes out at distance 0. Chosen because
//! the result does not depend on how the old triangles meet: shells that overlap or cross become
//! one. Before that, the model has its holes patched and its inside-out shells turned, by the
//! stages [`vulcan_geom::repair`] has for this: the grid holds distances only near faces, so it
//! cannot lay a surface across a wide opening. A boundary that stays open is closed where the
//! winding number says the inside ends (Jacobson et al., "Robust inside-outside segmentation
//! using generalized winding numbers", 2013).

use glam::DVec3;
use vulcan_geom::repair::{Shells, fill_holes, orient_outward};
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::weld::join_equal_corners;
use vulcan_geom::{Box3, Mesh};
use vulcan_task::{Cancelled, TaskContext};

use crate::distance::{DistanceGrid, joined};
use crate::solid::sort_shells;
use crate::{FaceFrom, Piece, PieceKind, ShapeError};

#[cfg(test)]
mod tests;

vulcan_prof::group!(REBUILD, "rebuild");

/// How far the grid holds distances on both sides of the surface, in cells.
const REACH_CELLS: f64 = 3.0;

/// How deep inside the new solid an old corner may lie and still be measured, in cells.
const DEEP_CELLS: f64 = 2.0;

/// The smallest hollow that is kept, mm³. A smaller one saves next to no material and is filled.
const SMALLEST_HOLLOW_MM3: f64 = 14.0;

/// The corners, or faces, one piece of a parallel loop takes.
const PIECE: usize = 1024;

/// The direction of the ray that tells inside from outside, askew to the lattice of the grid so
/// that it runs along none of the new faces' edges by rule.
const ASKEW: DVec3 = DVec3::new(0.3713, 0.5571, 0.7428);

/// A model drawn anew.
#[derive(Debug, Clone, PartialEq)]
pub struct Rebuilt {
    /// The part and the cavities, in the coordinates of the meshes given. Each face names in
    /// [`Piece::from`] the nearest face of those meshes, with 0 as [`FaceFrom::solid`] and the
    /// index of the mesh as [`FaceFrom::body`].
    pub pieces: Vec<Piece>,
    /// How far the new surface departs from the old one, or the old from the new, at most, in
    /// millimetres of the sized model. Measured at the new corners and at the old corners that are
    /// not deeper than two cells inside the new solid.
    pub off_mm: f64,
    /// The side of one cell of the grid the surface was drawn from, mm.
    pub cell_mm: f64,
}

/// Draws the surface of the solid that `bodies` enclose together anew, with lengths measured on the
/// meshes times `size`, axis by axis. The cell of the grid is `fineness_mm`, or larger where the
/// model is too big for that. A hollow under 14 mm³ is filled, and a scrap under one cell across
/// or without volume is left out. Fails with [`ShapeError::NotClosed`] where nothing is told to be inside.
pub fn rebuild(
    bodies: &[&Mesh],
    size: DVec3,
    fineness_mm: f64,
    task: &TaskContext,
) -> Result<Rebuilt, ShapeError> {
    vulcan_prof::scope!(REBUILD, "shape.rebuild");
    let patched = patched(bodies, task)?;
    let grid = DistanceGrid::of(
        &[&patched],
        size,
        fineness_mm,
        REACH_CELLS * fineness_mm,
        task,
    )?;
    let cell_mm = grid.cell_mm();
    let mut surface = grid.surface(0.0, task)?;
    leave_out_small(&mut surface, cell_mm, task)?;

    let old = bodies
        .iter()
        .map(|body| Old::new(body, size, task))
        .collect::<Result<Vec<_>, _>>()?;

    let unnamed = vec![None; surface.faces.len()];
    let mut pieces = sort_shells(surface.clone(), unnamed, task)?;
    if !pieces.iter().any(|piece| piece.kind == PieceKind::Part) {
        return Err(ShapeError::NotClosed);
    }

    let tree = SurfaceTree::new(&surface, task)?;
    let mut off_mm = old_off_mm(&old, &surface, &tree, DEEP_CELLS * cell_mm, task)?;
    for piece in &mut pieces {
        let new_off = task.map_chunks(&piece.mesh.vertices, PIECE, |_, part| {
            part.iter()
                .filter_map(|corner| Some(nearest(&old, corner.as_dvec3())?.0))
                .fold(0.0, f64::max)
        })?;
        off_mm = new_off.into_iter().fold(off_mm, f64::max);

        let mesh = &piece.mesh;
        let from = task.map_chunks(&mesh.faces, PIECE, |at, part| {
            (at * PIECE..)
                .zip(part)
                .map(|(face, _)| {
                    let [a, b, c] = mesh.corners(face).map(|corner| corner.as_dvec3());
                    nearest(&old, (a + b + c) / 3.0).map(|(_, from)| from)
                })
                .collect::<Vec<_>>()
        })?;
        piece.from = from.concat();
        for corner in &mut piece.mesh.vertices {
            *corner = (corner.as_dvec3() / size).as_vec3();
        }
    }
    Ok(Rebuilt {
        pieces,
        off_mm,
        cell_mm,
    })
}

/// All of `bodies` in one mesh, with the corners of each joined, its holes patched and each shell
/// facing the way its place among all the others asks: a cavity can be a body of its own.
fn patched(bodies: &[&Mesh], task: &TaskContext) -> Result<Mesh, Cancelled> {
    let welded = bodies
        .iter()
        .map(|body| Ok(join_equal_corners(body, task)?.mesh))
        .collect::<Result<Vec<_>, Cancelled>>()?;
    let mut mesh = joined(&welded);
    // The patch of a hole takes its winding from the faces around it, and which way a shell
    // faces is told only once it is closed.
    orient_outward(&mut mesh, task)?;
    let mut from = vec![0; mesh.faces.len()];
    fill_holes(&mut mesh, &mut from, task)?;
    orient_outward(&mut mesh, task)?;
    Ok(mesh)
}

/// One mesh that was given, sized, with the tree that finds its faces.
struct Old {
    mesh: Mesh,
    tree: SurfaceTree,
}

impl Old {
    fn new(body: &Mesh, size: DVec3, task: &TaskContext) -> Result<Old, Cancelled> {
        let vertices = body
            .vertices
            .iter()
            .map(|corner| (corner.as_dvec3() * size).as_vec3())
            .collect();
        let mesh = Mesh::new(vertices, body.faces.clone());
        let tree = SurfaceTree::new(&mesh, task)?;
        Ok(Old { mesh, tree })
    }
}

/// The distance from `point` to the nearest face of `old`, mm, and that face.
fn nearest(old: &[Old], point: DVec3) -> Option<(f64, FaceFrom)> {
    old.iter()
        .zip(0..)
        .filter_map(|(one, body)| {
            let hit = one
                .tree
                .nearest(&one.mesh, point, f64::INFINITY, None, None)?;
            let from = FaceFrom {
                solid: 0,
                body,
                face: hit.face,
            };
            Some((hit.distance_mm, from))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// How far the corners of `old` are from `surface` at most, mm, leaving out those more than
/// `deep_mm` inside it.
fn old_off_mm(
    old: &[Old],
    surface: &Mesh,
    tree: &SurfaceTree,
    deep_mm: f64,
    task: &TaskContext,
) -> Result<f64, Cancelled> {
    let mut off_mm = 0.0_f64;
    for one in old {
        let parts = task.map_chunks(&one.mesh.vertices, PIECE, |_, part| {
            part.iter()
                .filter_map(|corner| {
                    let point = corner.as_dvec3();
                    let hit = tree.nearest(surface, point, f64::INFINITY, None, None)?;
                    let buried = hit.distance_mm > deep_mm && is_inside(surface, tree, point);
                    (!buried).then_some(hit.distance_mm)
                })
                .fold(0.0, f64::max)
        })?;
        off_mm = parts.into_iter().fold(off_mm, f64::max);
    }
    Ok(off_mm)
}

/// Whether `point` is inside the closed `surface`: the first face a ray from it meets is then seen
/// from behind.
fn is_inside(surface: &Mesh, tree: &SurfaceTree, point: DVec3) -> bool {
    tree.first_hit(surface, point, ASKEW, f64::INFINITY)
        .is_some_and(|hit| hit.normal.dot(ASKEW) > 0.0)
}

/// Takes out of `surface` the hollows under [`SMALLEST_HOLLOW_MM3`], with what they hold, and the
/// shells under `cell_mm` across or without volume.
fn leave_out_small(surface: &mut Mesh, cell_mm: f64, task: &TaskContext) -> Result<(), Cancelled> {
    let shells = Shells::of(surface, task)?;
    let holders = shells.holders(surface, task)?;
    let mut bounds: Vec<Option<Box3>> = vec![None; shells.closed.len()];
    for (face, &shell) in shells.of_face.iter().enumerate() {
        let corners = surface.corners(face).map(|corner| corner.as_dvec3());
        let around = &mut bounds[shell as usize];
        *around = Box3::of(
            corners
                .into_iter()
                .chain(around.iter().flat_map(|held| [held.min, held.max])),
        );
    }
    let small: Vec<bool> = bounds
        .iter()
        .zip(&shells.six_volume)
        .map(|(bounds, &six_volume)| {
            let scrap = bounds.is_some_and(|held| held.size().max_element() < cell_mm);
            // The grid leaves pairs of triangles lying on each other where a corner of the old
            // surface stands on a point of its lattice.
            let flat = six_volume == 0.0;
            let pore = six_volume < 0.0 && f64::from(-six_volume) / 6.0 < SMALLEST_HOLLOW_MM3;
            scrap || flat || pore
        })
        .collect();
    let goes: Vec<bool> = (0..small.len())
        .map(|shell| {
            std::iter::successors(Some(shell), |&one| {
                holders[one].map(|holder| holder as usize)
            })
            .any(|one| small[one])
        })
        .collect();
    let mut shell_of = shells.of_face.iter();
    surface
        .faces
        .retain(|_| shell_of.next().is_some_and(|&shell| !goes[shell as usize]));
    Ok(())
}
