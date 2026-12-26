// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The closed shells of a mesh, and which of them bound the solid.

use std::collections::HashMap;

use glam::{DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_task::{Cancelled, TaskContext};

use super::scatter::{Triangle, triangle};
use super::winding::Winding;

mod buried;

/// Faces of a shell asked a question of, most of which must answer yes.
const SAMPLES: usize = 64;

/// How far past its face a sample stands, as a fraction of the shell's own diagonal: off
/// the face, and far short of any wall that could be around it.
const STAND_OFF: f32 = 1e-3;

/// A shell enclosing less than this over its area, in millimetres, is a sheet with no
/// inside: far under the finest cell a print asks for, and a body's ratio is a third of its
/// radius.
const FLAT_MM: f32 = 1e-3;

/// The shells of a mesh that bound the solid, and the winding number of all of it.
pub(crate) struct Bounding {
    /// Those shells as one surface, or `None` when that is all of the mesh.
    pub(crate) surface: Option<Mesh>,
    /// Built over all of the mesh where more than one shell bounds the solid, so the field
    /// signing them needs no hierarchy of its own (`Signer::of_shells`).
    pub(crate) winding: Option<Winding>,
}

/// The shells of `mesh` that bound the solid.
///
/// A shell lying inside another adds nothing to the solid, which is filled by the non-zero
/// rule, but a field built over it reads its outside as air and draws a surface around it.
/// Such a shell is left out of the field, and so is a face buried inside another shell.
pub(crate) fn outer_shells(mesh: &Mesh, task: &TaskContext) -> Result<Bounding, Cancelled> {
    let pieces = shells(mesh, task)?;
    if pieces.len() < 2 {
        return Ok(Bounding {
            surface: None,
            winding: None,
        });
    }

    let winding = Winding::build(mesh, task)?;
    let mut bounding = Vec::with_capacity(pieces.len());
    for piece in &pieces {
        task.check()?;
        bounding.push(!is_flat(piece) && !is_enclosed(piece, mesh, &winding));
    }
    let outer: Vec<&Mesh> = pieces
        .iter()
        .zip(&bounding)
        .filter_map(|(piece, bounds)| bounds.then_some(piece))
        .collect();
    if outer.len() > 1 {
        return Ok(Bounding {
            surface: Some(buried::unburied(&pieces, &bounding, task)?),
            winding: Some(winding),
        });
    }
    if outer.len() == pieces.len() || outer.is_empty() {
        return Ok(Bounding {
            surface: None,
            winding: Some(winding),
        });
    }

    Ok(Bounding {
        surface: Some(joined(outer)),
        winding: None,
    })
}

/// Whether `mesh` is what the pseudonormal signs exactly: a single shell, closed, every edge
/// shared by two faces. Shells that cross or a sheet with no inside are not.
pub(crate) fn is_one_manifold_shell(mesh: &Mesh, task: &TaskContext) -> Result<bool, Cancelled> {
    let (_, count) = labelled(mesh);
    task.check()?;
    Ok(count == 1 && is_closed(mesh))
}

/// The meshes as one, with the corners of each kept apart.
pub(crate) fn joined<'a>(meshes: impl IntoIterator<Item = &'a Mesh>) -> Mesh {
    let mut whole = Mesh::default();
    for mesh in meshes {
        let first = whole.vertices.len() as u32;
        whole.vertices.extend_from_slice(&mesh.vertices);
        whole.faces.extend(
            mesh.faces
                .iter()
                .map(|face| face.map(|corner| corner + first)),
        );
    }
    whole
}

/// Whether every edge of `mesh` is used once in each direction.
fn is_closed(mesh: &Mesh) -> bool {
    let mut uses: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    for face in &mesh.faces {
        for corner in 0..3 {
            let (from, to) = (face[corner], face[(corner + 1) % 3]);
            let (forward, back) = uses.entry((from.min(to), from.max(to))).or_default();
            *(if from < to { forward } else { back }) += 1;
        }
    }
    uses.values().all(|&used| used == (1, 1))
}

/// For each face the shell it is of, the faces joined through shared corners [union-find with
/// path halving, Tarjan and van Leeuwen, "Worst-case analysis of set union algorithms", 1984],
/// numbered in the order of each shell's first face, and how many shells there are.
fn labelled(mesh: &Mesh) -> (Vec<u32>, usize) {
    let mut parent: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    let find = |parent: &mut Vec<u32>, mut node: u32| {
        while parent[node as usize] != node {
            let up = parent[parent[node as usize] as usize];
            parent[node as usize] = up;
            node = up;
        }
        node
    };
    for face in &mesh.faces {
        let root = find(&mut parent, face[0]);
        for corner in &face[1..] {
            let other = find(&mut parent, *corner);
            parent[other as usize] = root;
        }
    }
    let mut numbers: HashMap<u32, u32> = HashMap::new();
    let labels = mesh
        .faces
        .iter()
        .map(|face| {
            let next = numbers.len() as u32;
            *numbers.entry(find(&mut parent, face[0])).or_insert(next)
        })
        .collect();
    (labels, numbers.len())
}

/// The shells of `mesh`, each with the corners it uses.
fn shells(mesh: &Mesh, task: &TaskContext) -> Result<Vec<Mesh>, Cancelled> {
    let (labels, count) = labelled(mesh);
    task.check()?;
    // Most models are one shell, which is told without copying it.
    if count < 2 {
        return Ok(Vec::new());
    }
    let mut shells = vec![Mesh::default(); count];
    // A corner belongs to one shell only, since shells share none.
    let mut moved = vec![u32::MAX; mesh.vertices.len()];
    for (face, &label) in mesh.faces.iter().zip(&labels) {
        let shell = &mut shells[label as usize];
        let corners = face.map(|corner| {
            let at = &mut moved[corner as usize];
            if *at == u32::MAX {
                *at = shell.vertices.len() as u32;
                shell.vertices.push(mesh.vertices[corner as usize]);
            }
            *at
        });
        shell.faces.push(corners);
    }
    task.check()?;
    Ok(shells)
}

/// The volume `mesh` encloses, below 0 where it faces inwards, mm³: the sum of the signed
/// tetrahedra from one of its corners [Zhang and Chen, "Efficient feature extraction for 2D/3D
/// objects in mesh representation", 2001].
fn signed_volume(mesh: &Mesh) -> f32 {
    let Some(&from) = mesh.vertices.first() else {
        return 0.0;
    };
    let sixfold: f64 = (0..mesh.faces.len())
        .map(|face| {
            let [a, b, c] = mesh.corners(face).map(|corner| (corner - from).as_dvec3());
            a.dot(b.cross(c))
        })
        .sum();
    (sixfold / 6.0) as f32
}

/// Whether `piece` encloses next to nothing for the surface it has.
fn is_flat(piece: &Mesh) -> bool {
    let area: f64 = (0..piece.faces.len())
        .map(|face| f64::from(triangle(piece, face).normal_unnormalized().length()) / 2.0)
        .sum();
    signed_volume(piece).abs() < FLAT_MM * area as f32
}

/// The length of the diagonal of the box from `min` to `max`, mm.
fn diagonal(min: &DVec3, max: &DVec3) -> f32 {
    (*max - *min).length() as f32
}

/// Whether most of `piece` has the rest of `mesh` standing around it: just outside its
/// faces the winding number of the whole is still that of the solid.
///
/// Most rather than all, because a shell resting in another often shares a face with it,
/// and just outside that face is the air both of them stand on.
fn is_enclosed(piece: &Mesh, mesh: &Mesh, winding: &Winding) -> bool {
    let Some(bounds) = piece.bounds() else {
        return false;
    };
    let stand_off = diagonal(&bounds.min, &bounds.max) * STAND_OFF;
    most_faces(piece, |centroid, normal| {
        winding.is_inside(mesh, centroid + normal * stand_off)
    })
}

/// Whether `asked` holds of most of up to [`SAMPLES`] faces of `piece`, spread over it, given
/// each one's centroid and unit normal; a face with no normal is not asked.
fn most_faces(piece: &Mesh, asked: impl Fn(Vec3, Vec3) -> bool) -> bool {
    let step = (piece.faces.len() / SAMPLES).max(1);
    let (mut count, mut held) = (0, 0);
    for face in (0..piece.faces.len()).step_by(step) {
        let corners = triangle(piece, face);
        let Some(normal) = corners.normal_unnormalized().try_normalize() else {
            continue;
        };
        let Triangle { a, b, c } = corners;
        count += 1;
        held += usize::from(asked((a + b + c) / 3.0, normal));
    }
    count > 0 && 2 * held > count
}
