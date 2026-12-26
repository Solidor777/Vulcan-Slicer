// SPDX-License-Identifier: AGPL-3.0-only
//! A mesh with its skin: the places where the skin is wanted split fine enough to show it, then
//! the corners pushed sideways.
//!
//! Each pass halves every edge that is too long, in both faces that share it, so that the mesh
//! stays closed (the edge bisection of adaptive meshing). Chosen because it needs nothing but the
//! edges, and both sides of an edge agree without being told of each other.

use std::collections::HashMap;

use glam::{DAffine3, DVec2, DVec3, Vec3};
use vulcan_task::{Cancelled, TaskContext};

use super::{Skin, level, sized_facing};
use crate::Mesh;

/// The faces, and the corners, one piece of a parallel loop takes.
const PIECE: usize = 4096;

/// How much longer the edges may be on the next try, when the last one gave too many faces.
const LONGER: f32 = 1.2;

/// A mesh being split.
struct Split {
    vertices: Vec<Vec3>,
    faces: Vec<[u32; 3]>,
    /// For each face, the face of the unsplit mesh it is part of.
    source: Vec<u32>,
}

/// The mesh with its skin, in its own coordinates, and how long the edges of the triangles where
/// the skin is wanted are at most, mm: the skin's step, or more to stay under `most_faces`. A mesh
/// that has more faces than that already is not split. Level faces are split too, though only their
/// rims move, so that the triangles at the rim do not fold over each other.
///
/// `shape` takes the mesh's coordinates to millimetres on the plate, as for its outlines; corners
/// under `smooth_below_mm` there are not pushed. A face keeps its number.
pub fn skinned(
    mesh: &Mesh,
    skin: &Skin,
    shape: DAffine3,
    smooth_below_mm: f32,
    most_faces: usize,
    task: &TaskContext,
) -> Result<(Mesh, f32), Cancelled> {
    let reach = skin.reach();
    let wanted = |source: u32, corners: [Vec3; 3]| {
        let sized = corners.map(|corner| (corner.as_dvec3() * skin.size).as_vec3());
        let facing = sized_facing(mesh, source, skin.size);
        skin.may_cover(reach.as_ref(), source, sized, facing)
    };
    let mut length = skin.settings.step_mm();
    let split = loop {
        match split(mesh, &wanted, shape, length, most_faces, task)? {
            Ok(split) => break split,
            Err(area) => {
                // No fewer faces than equal-sided triangles of this length cover the area.
                let least = (area / (most_faces as f64 * 3.0_f64.sqrt() / 4.0)).sqrt() as f32;
                length = least.max(length * LONGER);
            }
        }
    };
    let vertices = pushed(mesh, &split, skin, shape, smooth_below_mm, task)?;
    let origins = split
        .source
        .iter()
        .map(|&face| mesh.origin(face as usize))
        .collect();
    let skinned = Mesh::new(vertices, split.faces).with_origins(origins);
    Ok((skinned, length))
}

/// The mesh split until no edge of a triangle that is `wanted` is longer than `length`, mm.
/// `wanted` is asked with the face of `mesh` a triangle is part of and its corners. When that takes more
/// than `most_faces`, the area of the triangles that are `wanted` instead, square millimetres.
fn split(
    mesh: &Mesh,
    wanted: &impl Fn(u32, [Vec3; 3]) -> bool,
    shape: DAffine3,
    length: f32,
    most_faces: usize,
    task: &TaskContext,
) -> Result<Result<Split, f64>, Cancelled> {
    let mut split = Split {
        vertices: mesh.vertices.clone(),
        faces: mesh.faces.clone(),
        source: (0..mesh.faces.len() as u32).collect(),
    };
    let longest = f64::from(length) * f64::from(length);
    loop {
        task.check()?;
        // The new corner in the middle of each edge that is too long, by the edge's two ends.
        let mut middles = HashMap::new();
        let mut area = 0.0;
        for (face, &source) in split.faces.iter().zip(&split.source) {
            let corners = face.map(|corner| split.vertices[corner as usize]);
            if !wanted(source, corners) {
                continue;
            }
            let [a, b, c] = corners.map(|corner| shape.transform_point3(corner.as_dvec3()));
            area += (b - a).cross(c - a).length() / 2.0;
            for side in 0..3 {
                let (a, b) = (face[side], face[(side + 1) % 3]);
                let [from, to] = [a, b].map(|corner| split.vertices[corner as usize]);
                if shape
                    .transform_vector3((to - from).as_dvec3())
                    .length_squared()
                    > longest
                {
                    middles.entry(ends(a, b)).or_insert_with(|| {
                        split.vertices.push((from + to) * 0.5);
                        split.vertices.len() as u32 - 1
                    });
                }
            }
        }
        if middles.is_empty() {
            return Ok(Ok(split));
        }
        let mut faces = Vec::with_capacity(split.faces.len() * 2);
        let mut source = Vec::with_capacity(split.faces.len() * 2);
        for (&face, &from) in split.faces.iter().zip(&split.source) {
            cut_face(face, &middles, &split.vertices, shape, &mut faces);
            source.resize(faces.len(), from);
            if faces.len() > most_faces {
                return Ok(Err(area));
            }
        }
        split.faces = faces;
        split.source = source;
    }
}

fn ends(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// Adds to `faces` the parts of `face` that the middles on its edges leave, wound as it is.
fn cut_face(
    face: [u32; 3],
    middles: &HashMap<(u32, u32), u32>,
    vertices: &[Vec3],
    shape: DAffine3,
    faces: &mut Vec<[u32; 3]>,
) {
    let middle = |side: usize| {
        middles
            .get(&ends(face[side], face[(side + 1) % 3]))
            .copied()
    };
    let on = [middle(0), middle(1), middle(2)];
    let [a, b, c] = face;
    match on {
        [None, None, None] => faces.push(face),
        [Some(ab), Some(bc), Some(ca)] => {
            faces.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        _ => {
            // Turned so that the edge from `a` to `b` has a middle and the one from `c` to `a`
            // has none.
            let first = (0..3)
                .find(|&side| on[side].is_some() && on[(side + 2) % 3].is_none())
                .unwrap_or(0);
            let [a, b, c] = [0, 1, 2].map(|at| face[(first + at) % 3]);
            let Some(ab) = on[first] else { return };
            let Some(bc) = on[(first + 1) % 3] else {
                faces.extend([[a, ab, c], [ab, b, c]]);
                return;
            };
            faces.push([ab, b, bc]);
            let apart = |from: u32, to: u32| {
                let along = vertices[to as usize] - vertices[from as usize];
                shape.transform_vector3(along.as_dvec3()).length_squared()
            };
            // The shorter way across what is left.
            if apart(a, bc) <= apart(ab, c) {
                faces.extend([[a, ab, bc], [a, bc, c]]);
            } else {
                faces.extend([[a, ab, c], [ab, bc, c]]);
            }
        }
    }
}

/// What the upright faces round a corner say of it, each weighed by its angle there.
#[derive(Debug, Clone, Copy, Default)]
struct Round {
    /// The sum of the ways they look, level on the plate.
    out: DVec2,
    /// The angles of those that have the skin at the corner.
    covered: f64,
    /// The angles of all of them.
    all: f64,
}

/// The corners of `split`, pushed sideways where the faces of `mesh` round them have the skin.
fn pushed(
    mesh: &Mesh,
    split: &Split,
    skin: &Skin,
    shape: DAffine3,
    smooth_below_mm: f32,
    task: &TaskContext,
) -> Result<Vec<Vec3>, Cancelled> {
    let sized = |corner: Vec3| (corner.as_dvec3() * skin.size).as_vec3();
    let plate = |corner: u32| shape.transform_point3(split.vertices[corner as usize].as_dvec3());
    let reach = skin.reach();
    let parts = task.map_chunks(&split.faces, PIECE, |at, part| {
        let mut shares = Vec::new();
        for (face, &corners) in (at * PIECE..).zip(part) {
            let source = split.source[face];
            let whole = mesh.faces[source as usize]
                .map(|corner| shape.transform_point3(mesh.vertices[corner as usize].as_dvec3()));
            let Some(out) = level(whole) else { continue };
            let facing = sized_facing(mesh, source, skin.size);
            let shaped = corners.map(plate);
            for side in 0..3 {
                let along = shaped[(side + 1) % 3] - shaped[side];
                let back: DVec3 = shaped[(side + 2) % 3] - shaped[side];
                let angle = along.angle_between(back);
                if !angle.is_finite() {
                    continue;
                }
                let at = sized(split.vertices[corners[side] as usize]);
                let covered = skin.covers(reach.as_ref(), source, at, facing);
                shares.push((corners[side], out * angle, covered, angle));
            }
        }
        shares
    })?;
    let mut round = vec![Round::default(); split.vertices.len()];
    for part in parts {
        task.check()?;
        for (corner, out, covered, angle) in part {
            let round = &mut round[corner as usize];
            round.out += out;
            round.all += angle;
            if covered {
                round.covered += angle;
            }
        }
    }
    let back = shape.inverse();
    let moved = task.map_chunks(&split.vertices, PIECE, |at, part| {
        (at * PIECE..)
            .zip(part)
            .map(|(number, &corner)| {
                let round = round[number];
                let stands = shape.transform_point3(corner.as_dvec3());
                if round.covered == 0.0 || (stands.z as f32) < smooth_below_mm {
                    return corner;
                }
                let share = (round.covered / round.all) as f32;
                let push = f64::from(share * skin.amount_mm(sized(corner)));
                let way = round.out.normalize_or_zero() * push;
                back.transform_point3(stands + way.extend(0.0)).as_vec3()
            })
            .collect::<Vec<_>>()
    })?;
    Ok(moved.concat())
}
