// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Closing the holes of a mesh.

use std::collections::HashMap;

use glam::Vec3;
use vulcan_task::{Cancelled, TaskContext};

use super::cross;
use super::topology::{EdgeUse, edge_groups, edge_uses};
use super::triangulation::{MIN_NORMAL, ear_clipped, least_area, newell};
use crate::Mesh;

/// Longest loop whose patch is chosen by area. The choice costs the cube of the corner
/// count, so a longer loop, which in practice is a flat cut, is ear clipped in its plane.
const MAX_MINIMAL_RING: usize = 256;

/// Closes every boundary loop of a mesh with a patch of triangles wound like the surface
/// around them, and returns how many it closed. The new faces take the entry of `from` of the face
/// at the rim whose direction is nearest that of the loop. The corners of the mesh must be joined: on a
/// triangle soup every edge is a boundary. A loop with no plane at all, or a boundary that
/// branches so that it has no one way round, is left open.
pub fn fill_holes(
    mesh: &mut Mesh,
    from: &mut Vec<u32>,
    task: &TaskContext,
) -> Result<usize, Cancelled> {
    let mut filled = 0;
    for Ring { corners, rim } in boundary_loops(&edge_uses(mesh, task)?) {
        task.check()?;
        if patch(mesh, &corners) {
            from.resize(mesh.faces.len(), from[nearest_facing(mesh, &corners, &rim)]);
            filled += 1;
        }
    }
    Ok(filled)
}

/// A boundary loop: its corners, and for each the face on the edge that leaves it.
struct Ring {
    corners: Vec<u32>,
    rim: Vec<u32>,
}

/// An edge still to walk: the corner it ends on and the face it is an edge of.
type Onward = (u32, u32);

/// The face of `rim` whose direction is nearest that of the loop `corners`, the first of equals.
fn nearest_facing(mesh: &Mesh, corners: &[u32], rim: &[u32]) -> usize {
    let points: Vec<Vec3> = corners
        .iter()
        .map(|&index| mesh.vertices[index as usize])
        .collect();
    let way = newell(&points);
    let turn = |face: u32| {
        cross(mesh.corners(face as usize))
            .normalize_or_zero()
            .dot(way)
    };
    rim.iter()
        .copied()
        .reduce(|best, face| if turn(face) > turn(best) { face } else { best })
        .map_or(0, |face| face as usize)
}

/// The mesh's boundary loops, wound as a closing patch is.
/// An odd-use edge cannot pair off without one more face; a fin is closed by its own reverse.
fn boundary_loops(uses: &[EdgeUse]) -> Vec<Ring> {
    let mut onwards: HashMap<u32, Vec<Onward>> = HashMap::new();
    let mut starts = Vec::new();
    for group in edge_groups(uses).filter(|group| group.len() % 2 == 1) {
        let forward = group.iter().filter(|edge_use| edge_use.forward).count();
        let backward = group.len() - forward;
        let (low, high) = group[0].edge;
        let (from, to) = if forward > backward {
            (high, low)
        } else {
            (low, high)
        };
        // The face on the edge that walks it the way the surplus does.
        let Some(face) = group
            .iter()
            .find(|edge_use| edge_use.forward == (forward > backward))
            .map(|edge_use| edge_use.face)
        else {
            continue;
        };
        for _ in 0..forward.abs_diff(backward) {
            onwards.entry(from).or_default().push((to, face));
            starts.push(from);
        }
    }

    let mut rings = Vec::new();
    for start in starts {
        if onwards.get(&start).is_some_and(|ends| !ends.is_empty()) {
            rings.extend(walk(&mut onwards, start));
        }
    }
    rings
}

/// Follows boundary edges from `start` until they come back to it, taking each edge only
/// once. `None` for a walk that runs out of edges first, which a branching boundary does.
fn walk(onwards: &mut HashMap<u32, Vec<Onward>>, start: u32) -> Option<Ring> {
    let mut ring = Ring {
        corners: vec![start],
        rim: Vec::new(),
    };
    let mut at = start;
    loop {
        let (to, face) = onwards.get_mut(&at).and_then(Vec::pop)?;
        ring.rim.push(face);
        if to == start {
            return Some(ring);
        }
        ring.corners.push(to);
        at = to;
    }
}

/// Lays triangles over one loop, or returns `false` for a loop with no plane to lay them in. A
/// short loop takes the triangulation of least area [Barequet and Sharir, "Filling gaps in the
/// boundary of a polyhedron", 1995], which follows a bent boundary; a long one is ear clipped.
fn patch(mesh: &mut Mesh, ring: &[u32]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let points: Vec<Vec3> = ring
        .iter()
        .map(|&index| mesh.vertices[index as usize])
        .collect();
    let minimal = (ring.len() <= MAX_MINIMAL_RING)
        .then(|| least_area(&points))
        .flatten();
    let Some(faces) = minimal.or_else(|| ear_clipped(&points)) else {
        // A ring whose projection folds over itself would be a hole again if left short;
        // a fan at least closes it. One with no plane has nothing a fan could lie in.
        if newell(&points).length_squared() < MIN_NORMAL {
            return false;
        }
        fan(mesh, ring);
        return true;
    };
    mesh.faces.extend(
        faces
            .iter()
            .map(|face| face.map(|corner| ring[corner as usize])),
    );
    true
}

/// Closes the loop with a fan from one new vertex in its middle, which is what a loop too
/// long, too folded or too tangled to triangulate otherwise gets.
fn fan(mesh: &mut Mesh, ring: &[u32]) {
    let middle: Vec3 = ring
        .iter()
        .map(|&index| mesh.vertices[index as usize])
        .sum::<Vec3>()
        / ring.len() as f32;
    let hub = mesh.vertices.len() as u32;
    mesh.vertices.push(middle);
    for (at, corner) in ring.iter().enumerate() {
        mesh.faces.push([*corner, ring[(at + 1) % ring.len()], hub]);
    }
}
