// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Dropping triangles laid over others on the same three corners.

use std::collections::BTreeMap;

use vulcan_task::{Cancelled, TaskContext};

use super::topology::{Components, sorted};
use super::{PIECE, retain_faces};
use crate::Mesh;

/// A face's corners in ascending order, whether it winds that way, and its index.
type Keyed = ([u32; 3], bool, usize);

/// Drops the faces laid over others on the same three vertices without unbalancing an edge, and
/// returns how many went. A surface whose every edge is walked as often one way as the other
/// encloses a solid however often its faces coincide [Zhou et al., "Mesh arrangements for solid
/// geometry", 2016], so copies a surface needs to stay so are kept.
pub(super) fn remove_duplicate_faces(
    mesh: &mut Mesh,
    from: &mut Vec<u32>,
    task: &TaskContext,
) -> Result<usize, Cancelled> {
    let extra = duplicate_faces(mesh, task)?;
    let mut dropped = vec![false; mesh.faces.len()];
    for index in &extra {
        dropped[*index] = true;
    }
    retain_faces(mesh, from, |at, _| !dropped[at]);
    Ok(extra.len())
}

/// The faces to drop where several cover the same three vertices, ascending. Opposite-wound pairs
/// go whole; of the rest the first stays, and further ones only where their edges need them.
fn duplicate_faces(mesh: &Mesh, task: &TaskContext) -> Result<Vec<usize>, Cancelled> {
    let keyed = faces_by_corners(mesh, task)?;
    let mut dropped = Vec::new();
    // The dropped faces that wind with the surplus of their group: only they change the balance
    // of an edge.
    let mut spare = Vec::new();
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
        spare.extend(
            group
                .iter()
                .filter(|face| face.1 == (forward > backward) && Some(face.2) != keep)
                .take(forward.abs_diff(backward).saturating_sub(1))
                .map(|face| face.2),
        );
        dropped.extend(
            group
                .iter()
                .map(|face| face.2)
                .filter(|index| Some(*index) != keep),
        );
    }
    dropped.sort_unstable();
    if !spare.is_empty() {
        spare.sort_unstable();
        let needed = needed_copies(mesh, &spare, task)?;
        dropped.retain(|face| needed.binary_search(face).is_err());
    }
    Ok(dropped)
}

/// Those of the `spare` faces that have to stay, ascending. Spare faces that share edges go or
/// stay together: they stay when without them their edges would be further out of balance, and go
/// when they are a closed copy, a shell laid over itself, or one too many.
fn needed_copies(
    mesh: &Mesh,
    spare: &[usize],
    task: &TaskContext,
) -> Result<Vec<usize>, Cancelled> {
    // For each edge of a spare face: the spare faces on it, and how much more often they walk
    // it from its lower corner than towards it.
    let mut edges: BTreeMap<(u32, u32), (Vec<u32>, i64)> = BTreeMap::new();
    let mut marked = vec![false; mesh.vertices.len()];
    for (at, &face) in (0u32..).zip(spare) {
        for (edge, way) in sides(mesh.faces[face]) {
            marked[edge.0 as usize] = true;
            let entry = edges.entry(edge).or_default();
            entry.0.push(at);
            entry.1 += way;
        }
    }
    let parts = task.map_chunks(&mesh.faces, PIECE, |_, part| {
        part.iter()
            .filter(|face| face.iter().any(|&corner| marked[corner as usize]))
            .flat_map(|&face| sides(face))
            .filter(|(edge, _)| edges.contains_key(edge))
            .collect::<Vec<_>>()
    })?;
    let mut balance: BTreeMap<(u32, u32), i64> = BTreeMap::new();
    for (edge, way) in parts.into_iter().flatten() {
        *balance.entry(edge).or_default() += way;
    }

    let joins = edges
        .values()
        .flat_map(|(on, _)| on.windows(2).map(|pair| [pair[0], pair[1]]));
    let (labels, count) = Components::joined(spare.len(), joins, task)?.labels();
    let mut worse = vec![0i64; count];
    for (edge, (on, taken)) in &edges {
        let before = balance.get(edge).copied().unwrap_or(0);
        worse[labels[on[0] as usize] as usize] += (before - taken).abs() - before.abs();
    }
    Ok(spare
        .iter()
        .zip(&labels)
        .filter(|&(_, &label)| worse[label as usize] > 0)
        .map(|(&face, _)| face)
        .collect())
}

/// The three edges of a face, each as its corners lower first, and `1` when the face walks it
/// from the lower one, else `-1`.
fn sides(face: [u32; 3]) -> impl Iterator<Item = ((u32, u32), i64)> {
    (0..3).map(move |corner| {
        let (from, to) = (face[corner], face[(corner + 1) % 3]);
        ((from.min(to), from.max(to)), if from < to { 1 } else { -1 })
    })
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
