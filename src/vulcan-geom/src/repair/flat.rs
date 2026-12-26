// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Removing triangles that enclose no area.

use std::collections::HashMap;

use vulcan_task::{Cancelled, TaskContext};

use super::duplicates::remove_duplicate_faces;
use super::{PIECE, cross, retain_faces};
use crate::Mesh;

/// How near two corners of a face with no area must stand to be one point, mm. Corners meant as
/// one point differ in the last bits of an `f32`, far under this; a sliver whose corners are
/// further apart is left whole.
const COINCIDENT_MM: f32 = 1e-4;

/// Welds the corners of a zero-area face on one point and drops degenerate faces; returns the
/// count. Collapsing a zero-length edge keeps a closed surface closed.
pub(super) fn collapse_flat_faces(
    mesh: &mut Mesh,
    from: &mut Vec<u32>,
    task: &TaskContext,
) -> Result<usize, Cancelled> {
    let mut onto: HashMap<u32, u32> = HashMap::new();
    for face in flat_faces(mesh, task)? {
        for (one, other) in [(face[0], face[1]), (face[1], face[2]), (face[0], face[2])] {
            let gap = mesh.vertices[one as usize] - mesh.vertices[other as usize];
            if one != other && gap.length() <= COINCIDENT_MM {
                let (one, other) = (root(&onto, one), root(&onto, other));
                if one != other {
                    onto.insert(one.max(other), one.min(other));
                }
            }
        }
    }
    if onto.is_empty() {
        return Ok(0);
    }
    for face in &mut mesh.faces {
        for corner in face.iter_mut() {
            *corner = root(&onto, *corner);
        }
    }
    let before = mesh.faces.len();
    retain_faces(mesh, from, |_, [a, b, c]| a != b && b != c && a != c);
    // A face the weld folded onto another is that one's reverse, and the two go together.
    remove_duplicate_faces(mesh, from, task)?;
    Ok(before - mesh.faces.len())
}

/// The corner `corner` was welded onto, through every weld after it.
fn root(onto: &HashMap<u32, u32>, mut corner: u32) -> u32 {
    while let Some(next) = onto.get(&corner) {
        corner = *next;
    }
    corner
}

/// The faces whose corners enclose no area at all.
fn flat_faces(mesh: &Mesh, task: &TaskContext) -> Result<Vec<[u32; 3]>, Cancelled> {
    let parts = task.map_chunks(&mesh.faces, PIECE, |_, part| {
        part.iter()
            .filter(|face| {
                let corners = face.map(|corner| mesh.vertices[corner as usize]);
                cross(corners).length_squared() == 0.0
            })
            .copied()
            .collect::<Vec<_>>()
    })?;
    Ok(parts.concat())
}
