// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Dropping triangles laid over others on the same three corners.

use vulcan_task::{Cancelled, TaskContext};

use super::PIECE;
use super::topology::sorted;
use crate::Mesh;

/// A face's corners in ascending order, whether it winds that way, and its index.
type Keyed = ([u32; 3], bool, usize);

/// Drops the faces laid over others on the same three vertices without changing what the
/// surface encloses, and returns how many went.
pub(super) fn remove_duplicate_faces(
    mesh: &mut Mesh,
    task: &TaskContext,
) -> Result<usize, Cancelled> {
    let extra = duplicate_faces(mesh, task)?;
    let mut dropped = vec![false; mesh.faces.len()];
    for index in &extra {
        dropped[*index] = true;
    }
    let mut at = 0;
    mesh.faces.retain(|_| {
        let keep = !dropped[at];
        at += 1;
        keep
    });
    Ok(extra.len())
}

/// The faces to drop where several cover the same three vertices, ascending. Opposite-wound pairs
/// go whole; of the rest the first stays, so no edge is unbalanced.
fn duplicate_faces(mesh: &Mesh, task: &TaskContext) -> Result<Vec<usize>, Cancelled> {
    let keyed = faces_by_corners(mesh, task)?;
    let mut dropped = Vec::new();
    for group in keyed
        .chunk_by(|a, b| a.0 == b.0)
        .filter(|group| group.len() > 1)
    {
        let forward = group.iter().filter(|face| face.1).count();
        let backward = group.len() - forward;
        let keep = match forward.cmp(&backward) {
            std::cmp::Ordering::Greater => group.iter().find(|face| face.1),
            std::cmp::Ordering::Less => group.iter().find(|face| !face.1),
            std::cmp::Ordering::Equal => None,
        }
        .map(|face| face.2);
        dropped.extend(
            group
                .iter()
                .map(|face| face.2)
                .filter(|index| Some(*index) != keep),
        );
    }
    dropped.sort_unstable();
    Ok(dropped)
}

/// Every face under its corners, sorted, so that faces on the same three are adjacent.
fn faces_by_corners(mesh: &Mesh, task: &TaskContext) -> Result<Vec<Keyed>, Cancelled> {
    let parts = task.map_chunks(&mesh.faces, PIECE, |at, part| {
        (at * PIECE..)
            .zip(part)
            .map(|(index, face)| {
                let mut key = *face;
                key.sort_unstable();
                let ascending = [key, [key[1], key[2], key[0]], [key[2], key[0], key[1]]];
                (key, ascending.contains(face), index)
            })
            .collect::<Vec<Keyed>>()
    })?;
    sorted(parts, mesh.vertices.len(), |face| face.0[0], task)
}
