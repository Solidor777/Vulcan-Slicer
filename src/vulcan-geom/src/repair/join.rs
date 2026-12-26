// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Joining corners that are near but not equal.

use std::collections::HashMap;

use glam::Vec3;
use vulcan_task::{Cancelled, TaskContext};

use super::{PIECE, retain_faces};
use crate::Mesh;

/// 2.5 so the eight nearest cells suffice: matches in the other nineteen are over 1.25 distances
/// off.
const CELL_SCALE: f32 = 2.5;

/// What joining near corners changed.
pub(super) struct Joined {
    pub corners_joined: usize,
    /// Faces that collapsed to a line or a point.
    pub faces_dropped: usize,
}

/// Merges every corner within `distance_mm` of an earlier kept one into it, and drops the faces
/// that collapse. A hash grid of the kept corners finds them in constant time a corner [Teschner
/// et al., "Optimized spatial hashing for collision detection of deformable objects", 2003]; a kept
/// corner never moves, so merges do not chain across more than the distance.
pub(super) fn join_near_corners(
    mesh: &mut Mesh,
    from: &mut Vec<u32>,
    distance_mm: f32,
    task: &TaskContext,
) -> Result<Joined, Cancelled> {
    let mut joined = Joined {
        corners_joined: 0,
        faces_dropped: 0,
    };
    if distance_mm <= 0.0 {
        return Ok(joined);
    }
    let cell = distance_mm * CELL_SCALE;
    let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let mut onto = Vec::with_capacity(mesh.vertices.len());
    for (at, &point) in mesh.vertices.iter().enumerate() {
        if at % PIECE == 0 {
            task.check()?;
        }
        let nearby = probe_cells(point, cell);
        let existing = nearby
            .iter()
            .filter_map(|key| cells.get(key))
            .flatten()
            .copied()
            .find(|&other| {
                mesh.vertices[other as usize].distance_squared(point) <= distance_mm * distance_mm
            });
        joined.corners_joined += usize::from(existing.is_some());
        onto.push(existing.unwrap_or_else(|| {
            cells.entry(nearby[0]).or_default().push(at as u32);
            at as u32
        }));
    }

    let before = mesh.faces.len();
    for face in &mut mesh.faces {
        *face = face.map(|corner| onto[corner as usize]);
    }
    retain_faces(mesh, from, |_, [a, b, c]| a != b && b != c && a != c);
    joined.faces_dropped = before - mesh.faces.len();
    Ok(joined)
}

/// The eight cells a match for `point` could be in, its own cell first. Only kept corners are
/// stored; the other nineteen cannot hold a match, see `CELL_SCALE`.
fn probe_cells(point: Vec3, cell: f32) -> [[i64; 3]; 8] {
    let scaled = point / cell;
    let mut home = [0i64; 3];
    let mut step = [0i64; 3];
    for axis in 0..3 {
        let floor = scaled[axis].floor();
        home[axis] = floor as i64;
        step[axis] = if scaled[axis] - floor < 0.5 { -1 } else { 1 };
    }

    let mut cells = [[0i64; 3]; 8];
    for (corner, out) in cells.iter_mut().enumerate() {
        for axis in 0..3 {
            out[axis] = home[axis]
                + if corner >> axis & 1 == 1 {
                    step[axis]
                } else {
                    0
                };
        }
    }
    cells
}
