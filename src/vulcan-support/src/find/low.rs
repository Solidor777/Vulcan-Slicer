// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The corners of a placed model, and those of them that hang lower than what is round them.

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;
use vulcan_task::{Cancelled, TaskContext};

/// How much lower than every vertex it shares a face with a vertex has to hang to be a
/// low point, millimetres: above float noise at plate scale, under any printable step.
const LOWER_BY_MM: f32 = 1e-4;

/// The corners or triangles one piece of a parallel loop takes.
const PIECE: usize = 4096;

/// The corners of `mesh` after `to_plate`, millimetres.
pub(super) fn placed(
    mesh: &Mesh,
    to_plate: DAffine3,
    task: &TaskContext,
) -> Result<Vec<Vec3>, Cancelled> {
    let parts = task.map_chunks(&mesh.vertices, PIECE, |_, part| {
        part.iter()
            .map(|vertex| to_plate.transform_point3(vertex.as_dvec3()).as_vec3())
            .collect::<Vec<_>>()
    })?;
    Ok(parts.concat())
}

/// The corners of a welded mesh, placed at `points`, that hang lower than every vertex they share
/// a face with and whose faces look down on the whole, so that material begins above them and the
/// bottom of a pit is left out.
pub(super) fn low_points(
    mesh: &Mesh,
    points: &[Vec3],
    task: &TaskContext,
) -> Result<Vec<Vec3>, Cancelled> {
    let mut lowest_beside = vec![f32::INFINITY; points.len()];
    // The sum over each corner's faces of their normals, each as long as twice its face's area.
    let mut facing_z = vec![0.0f32; points.len()];
    for part in mesh.faces.chunks(PIECE) {
        task.check()?;
        for face in part {
            let [a, b, c] = face.map(|corner| points[corner as usize]);
            let up = (b - a).cross(c - a).z;
            for corner in 0..3 {
                let at = face[corner] as usize;
                let one = points[face[(corner + 1) % 3] as usize];
                let two = points[face[(corner + 2) % 3] as usize];
                lowest_beside[at] = lowest_beside[at].min(one.z).min(two.z);
                facing_z[at] += up;
            }
        }
    }

    Ok(points
        .iter()
        .zip(lowest_beside.iter().zip(&facing_z))
        .filter(|(point, (beside, facing))| {
            beside.is_finite() && point.z + LOWER_BY_MM < **beside && **facing < 0.0
        })
        .map(|(point, _)| *point)
        .collect())
}
