// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Hollowing a model: the cavity that leaves a wall of a given thickness.
//!
//! The cavity is a surface of the signed distance to the model on a sparse grid
//! ([`DistanceGrid`]), a little further in than the wall. The model's own surface is not
//! remeshed. A distance field is chosen over offsetting the triangles because its surfaces never
//! cross themselves.

use glam::{DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::repair::Shells;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Cancelled, TaskContext};

use crate::distance::DistanceGrid;
use crate::solid::Solid;
use crate::{FaceFrom, PieceKind, ShapeError};

mod kept;
#[cfg(test)]
mod tests;

vulcan_prof::group!(HOLLOW, "hollow");

/// The cell of the grid on a wall that is thick enough for it, mm.
const CELL_MM: f64 = 0.2;

/// The largest cell the area of a model asks for, mm.
const COARSEST_CELL_MM: f64 = 0.8;

/// The cells a wall is given at least, so that the grid can tell its two sides apart.
const CELLS_PER_WALL: f64 = 3.0;

/// The squares of one cell the surface of a model may be cut into. The cost of the grid follows
/// the area over the square of the cell, so this bounds the cost of a large model.
const MOST_SQUARES: f64 = 7.0e6;

/// How far past the wall the cavity is cut, in cells. Drawing the surface moves a corner by up to
/// half a cell, so this keeps the wall asked for the thinnest one.
const WALL_MARGIN_CELLS: f64 = 0.5;

/// How near its distance a corner is brought, mm.
const SETTLED_MM: f64 = 1e-6;

/// The most steps that bring one corner to its distance. In an inner corner each step goes to one
/// of the walls, and the distance to the other shrinks by the square of the cosine between them.
const STEPS: usize = 12;

/// The times the faces that pass too near are moved off.
const PASSES: usize = 6;

/// The corners and faces one piece of a parallel loop takes.
const PIECE: usize = 2048;

/// The cavity of a model, and its outside where that had to be made anew.
#[derive(Debug, Clone, PartialEq)]
pub struct Hollowed {
    /// Only when shells of the bodies had to be joined: the outside of the joined solid with the
    /// hollows that bodies facing outwards held, and for each of its faces where it came from, with
    /// [`FaceFrom::body`] the index in the bodies given. It takes the place of the bodies that face
    /// outwards; a body that faces inwards is not in it and stays.
    pub part: Option<(Mesh, Vec<Option<FaceFrom>>)>,
    /// The new cavity, facing inwards. Empty when no place is thick enough.
    pub cavity: Mesh,
    /// The side of one cell of the grid the cavity was drawn from, mm.
    pub cell_mm: f64,
    /// Whether that cell is larger than the wall asks for.
    pub coarser: bool,
}

/// Hollows the solid of `bodies`, the parts and cavities of one model, each with its corners
/// joined, leaving a wall of at least `wall_mm`. `size` is the scale of the model, axis by axis;
/// the wall is measured after it, and all meshes are in the coordinates of the bodies. A hollow the
/// model already has stays, with a wall round it. A cavity forms where the model is thicker than
/// two walls; spaces too small to drain stay solid.
pub fn hollow(
    bodies: &[&Mesh],
    size: DVec3,
    wall_mm: f64,
    task: &TaskContext,
) -> Result<Hollowed, ShapeError> {
    vulcan_prof::scope!(HOLLOW, "shape.hollow");
    task.check()?;
    let joined = joined_outside(bodies, task)?;
    let solid: Vec<&Mesh> = match &joined {
        // The joined surface holds the hollows of the bodies too.
        Some(joined) => vec![&joined.whole],
        None => bodies.to_vec(),
    };

    let wanted = CELL_MM.min(wall_mm / CELLS_PER_WALL);
    let mut cell = wanted
        .max((area_mm2(&solid, size) / MOST_SQUARES).sqrt())
        .min(COARSEST_CELL_MM);
    // A grid may take a larger cell than asked, and the level of the cut follows the cell.
    let grid = loop {
        let grid =
            DistanceGrid::of_depth(&solid, size, cell, wall_mm + WALL_MARGIN_CELLS * cell, task)?;
        // The grid keeps its cell as `f32`.
        if grid.cell_mm() as f32 <= cell as f32 {
            break grid;
        }
        cell = grid.cell_mm();
    };
    let level = wall_mm + WALL_MARGIN_CELLS * cell;
    let surface = grid.surface(-level, task)?;
    drop(grid);

    let mut cavity = kept::kept(surface, task)?;
    stand_off(&mut cavity, &sized(&solid, size), wall_mm, level, task)?;
    for corner in &mut cavity.vertices {
        *corner = (corner.as_dvec3() / size).as_vec3();
    }
    // The surface faces out of the empty space; a cavity faces into it.
    for face in &mut cavity.faces {
        face.swap(1, 2);
    }
    Ok(Hollowed {
        part: joined.map(|joined| joined.outside),
        cavity,
        cell_mm: cell,
        coarser: cell as f32 > wanted as f32,
    })
}

/// The meshes as one, scaled by `size`, with the corners of each kept apart.
fn sized(meshes: &[&Mesh], size: DVec3) -> Mesh {
    let mut whole = Mesh::default();
    for mesh in meshes {
        let first = whole.vertices.len() as u32;
        let corners = mesh.vertices.iter();
        whole
            .vertices
            .extend(corners.map(|corner| (corner.as_dvec3() * size).as_vec3()));
        let faces = mesh.faces.iter();
        whole
            .faces
            .extend(faces.map(|face| face.map(|corner| first + corner)));
    }
    whole
}

/// Moves the corners of `cavity` away from `model` until none stands nearer than `level_mm` and
/// the looked-at points of no face are nearer than `wall_mm`.
///
/// The surface drawn from the grid rounds an inner corner of the model with flat triangles, whose
/// corners the drawing moves and whose middles cut toward the model. So each corner is set against
/// the triangles of the model themselves, and where a face still passes too near, at the middle of
/// a side or at its centre, its corners go out by what it lacks.
fn stand_off(
    cavity: &mut Mesh,
    model: &Mesh,
    wall_mm: f64,
    level_mm: f64,
    task: &TaskContext,
) -> Result<(), Cancelled> {
    vulcan_prof::scope!(HOLLOW, "shape.hollow.stand_off");
    let tree = SurfaceTree::new(model, task)?;
    // Nothing further off than this is too near.
    let nearest = |point: DVec3| tree.nearest(model, point, level_mm, None, None);
    let settle = |corner: Vec3, target: f64| {
        let mut point = corner.as_dvec3();
        for _ in 0..STEPS {
            let Some(hit) = tree.nearest(model, point, target, None, None) else {
                break;
            };
            let off = point - hit.at;
            let distance = off.length();
            if distance >= target - SETTLED_MM || distance <= SETTLED_MM {
                break;
            }
            point = hit.at + off * (target / distance);
        }
        point.as_vec3()
    };

    let mut targets = vec![level_mm; cavity.vertices.len()];
    // For each corner, how much further off it has to go. The first pass looks at all of them.
    let mut lack = vec![0.0_f64; cavity.vertices.len()];
    for pass in 0..=PASSES {
        task.for_chunks_mut(&mut cavity.vertices, PIECE, |piece, corners| {
            let at = piece * PIECE;
            let asked = targets[at..].iter().zip(&lack[at..]);
            for (corner, (&target, &lack)) in corners.iter_mut().zip(asked) {
                if pass == 0 || lack > 0.0 {
                    *corner = settle(*corner, target);
                }
            }
        })?;
        if pass == PASSES {
            break;
        }
        let missing = task.map_chunks(&cavity.faces, PIECE, |_, faces| {
            faces
                .iter()
                .map(|face| {
                    // A face none of whose corners has moved was found to pass far enough off.
                    if pass > 0 && face.iter().all(|&corner| lack[corner as usize] <= 0.0) {
                        return 0.0;
                    }
                    let [a, b, c] = face.map(|corner| cavity.vertices[corner as usize].as_dvec3());
                    [
                        (a + b) / 2.0,
                        (b + c) / 2.0,
                        (c + a) / 2.0,
                        (a + b + c) / 3.0,
                    ]
                    .into_iter()
                    .filter_map(nearest)
                    .map(|hit| wall_mm - hit.distance_mm)
                    .fold(0.0, f64::max)
                })
                .collect::<Vec<_>>()
        })?;
        lack.fill(0.0);
        for (face, &missing) in cavity.faces.iter().zip(missing.iter().flatten()) {
            for &corner in face {
                lack[corner as usize] = lack[corner as usize].max(missing);
            }
        }
        if lack.iter().all(|&lack| lack <= 0.0) {
            break;
        }
        for (target, &lack) in targets.iter_mut().zip(&lack) {
            *target += lack;
        }
    }
    Ok(())
}

/// Bodies whose shells overlapped, joined.
struct Joined {
    /// The whole surface of the solid, hollows included.
    whole: Mesh,
    /// What [`Hollowed::part`] hands back.
    outside: (Mesh, Vec<Option<FaceFrom>>),
}

/// The bodies joined into one solid, or `None` when joining changes no face of theirs. A layer
/// adds up windings, so where two shells overlap, one cavity would take away only one of them.
fn joined_outside(bodies: &[&Mesh], task: &TaskContext) -> Result<Option<Joined>, ShapeError> {
    vulcan_prof::scope!(HOLLOW, "shape.hollow.join");
    let mut shells = 0;
    for body in bodies {
        shells += Shells::of(body, task)?.closed.len();
    }
    // One shell has nothing to overlap with, and needs not be closed.
    if shells < 2 {
        return Ok(None);
    }
    let solid = Solid::of(0, bodies, task)?;
    let (whole, from) = solid.mesh();
    let faces: usize = bodies.iter().map(|body| body.faces.len()).sum();
    let unchanged = from.len() == faces
        && from.iter().enumerate().all(|(face, from)| {
            from.is_some_and(|from| {
                let before = bodies[from.body as usize].corners(from.face as usize);
                same_corners(whole.corners(face), before)
            })
        });
    if unchanged {
        return Ok(None);
    }

    // A body that faces inwards is a cavity of its own, which the caller keeps.
    let inward: Vec<bool> = bodies.iter().map(|body| six_volume(body) < 0.0).collect();
    let mut outside = (Mesh::default(), Vec::new());
    for piece in solid.pieces(task)? {
        let first = outside.0.vertices.len() as u32;
        outside.0.vertices.extend_from_slice(&piece.mesh.vertices);
        for (face, from) in piece.mesh.faces.iter().zip(piece.from) {
            let of_cavity_body = from.is_some_and(|from| inward[from.body as usize]);
            // A hollow inside an outward body has no other place to stay in.
            if piece.kind == PieceKind::Part || !of_cavity_body {
                outside.0.faces.push(face.map(|corner| first + corner));
                outside.1.push(from);
            }
        }
    }
    // Leaves out the corners of the faces that were not taken.
    outside.0 = vulcan_geom::weld::join_equal_corners(&outside.0, task)?.mesh;
    Ok(Some(Joined { whole, outside }))
}

/// Whether two triangles have the same three corners, in any order.
fn same_corners(a: [glam::Vec3; 3], b: [glam::Vec3; 3]) -> bool {
    a.iter().all(|corner| b.contains(corner))
}

/// Six times the signed volume of a closed mesh, below 0 when it faces inwards: the sum of the
/// signed tetrahedra to one of its corners (Zhang and Chen, "Efficient feature extraction for
/// 2D/3D objects in mesh representation", 2001).
fn six_volume(mesh: &Mesh) -> f64 {
    let Some(&origin) = mesh.vertices.first() else {
        return 0.0;
    };
    (0..mesh.faces.len())
        .map(|face| {
            let [a, b, c] = mesh.corners(face).map(|v| (v - origin).as_dvec3());
            a.dot(b.cross(c))
        })
        .sum()
}

/// The area of the meshes scaled by `size`, mm².
fn area_mm2(meshes: &[&Mesh], size: DVec3) -> f64 {
    meshes
        .iter()
        .flat_map(|mesh| (0..mesh.faces.len()).map(|face| mesh.corners(face)))
        .map(|corners| {
            let [a, b, c] = corners.map(|corner| corner.as_dvec3() * size);
            (b - a).cross(c - a).length() / 2.0
        })
        .sum()
}
