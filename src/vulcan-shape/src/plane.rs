// SPDX-License-Identifier: AGPL-3.0-only
//! Cutting a model in two with a plane.

use glam::DVec3;
use vulcan_geom::Mesh;
use vulcan_task::TaskContext;

use crate::solid::{Solid, sort_shells};
use crate::{FaceFrom, Piece, PieceKind, ShapeError};

mod clip;
mod section;
#[cfg(test)]
mod tests;

vulcan_prof::group!(PLANE, "plane");

/// The two sides of a cut model. Each is its part and its cavities as [`sort_shells`] splits them,
/// then its patterns, and is empty when nothing of the model lies on that side.
#[derive(Debug, Clone, PartialEq)]
pub struct Halves {
    /// The side the normal points away from.
    pub this: Vec<Piece>,
    /// The side the normal points into.
    pub other: Vec<Piece>,
}

/// Cuts the model made of `bodies` with the plane through `at` square to `normal`, a direction of
/// length 1, both in the coordinates of the meshes (millimetres), and closes both halves over the
/// cut. Each body says whether it is a pattern.
///
/// The bodies that are no pattern are joined first, as [`Solid::of`] does, so that the cut face of a
/// hollow model is a ring and shells that run through each other give one outline. A pattern
/// reaches into the wall around it and stays a body of its own, so each is cut by itself and comes
/// out as [`PieceKind::Infill`].
///
/// Only the faces the plane crosses are split; every other face keeps its corners.
/// [`FaceFrom::solid`] is 0, [`FaceFrom::body`] the index in `bodies`, and a face of the cut has no
/// origin. Each mesh must be closed and have its corners joined.
pub fn cut(
    bodies: &[(&Mesh, bool)],
    at: DVec3,
    normal: DVec3,
    task: &TaskContext,
) -> Result<Halves, ShapeError> {
    vulcan_prof::scope!(PLANE, "shape.plane.cut");
    task.check()?;
    // The index in `bodies` of each body that is joined.
    let walls: Vec<u32> = (0..bodies.len() as u32)
        .filter(|&body| !bodies[body as usize].1)
        .collect();
    let meshes: Vec<&Mesh> = walls.iter().map(|&body| bodies[body as usize].0).collect();
    let (joined, joined_from) = Solid::of(0, &meshes, task)?.mesh();

    let [this, other] = clip::halves(&joined, at, normal, task)?;
    let pieces = |half: clip::Half| {
        let from = half
            .from
            .iter()
            .map(|face| {
                face.and_then(|face| joined_from[face as usize])
                    .map(|from| FaceFrom {
                        body: walls[from.body as usize],
                        ..from
                    })
            })
            .collect();
        sort_shells(half.mesh, from, task)
    };
    let mut halves = Halves {
        this: pieces(this)?,
        other: pieces(other)?,
    };
    for (body, &(pattern, is_pattern)) in (0..).zip(bodies) {
        if !is_pattern {
            continue;
        }
        let [this, other] = clip::halves(pattern, at, normal, task)?;
        for (side, half) in [(&mut halves.this, this), (&mut halves.other, other)] {
            if half.mesh.faces.is_empty() {
                continue;
            }
            let from = |face| FaceFrom {
                solid: 0,
                body,
                face,
            };
            side.push(Piece {
                kind: PieceKind::Infill,
                from: half.from.into_iter().map(|face| face.map(from)).collect(),
                mesh: half.mesh,
            });
        }
    }
    Ok(halves)
}
