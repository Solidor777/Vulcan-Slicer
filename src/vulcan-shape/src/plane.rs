// SPDX-License-Identifier: AGPL-3.0-only
//! Cutting a model in two with a plane.

use glam::DVec3;
use vulcan_geom::Mesh;
use vulcan_task::TaskContext;

use crate::solid::sort_shells;
use crate::{FaceFrom, Piece, ShapeError};

mod clip;
mod section;
#[cfg(test)]
mod tests;

vulcan_prof::group!(PLANE, "plane");

/// The two sides of a cut model. Each is its part and its cavities as [`sort_shells`] splits them,
/// and is empty when nothing of the model lies on that side.
#[derive(Debug, Clone, PartialEq)]
pub struct Halves {
    /// The side the normal points away from.
    pub this: Vec<Piece>,
    /// The side the normal points into.
    pub other: Vec<Piece>,
}

/// Cuts the model made of `bodies` with the plane through `at` square to `normal`, a direction of
/// length 1, both in the coordinates of the meshes (millimetres), and closes both halves over the
/// cut. All bodies go through together, so that the cut face of a hollow model is a ring.
///
/// Only the faces the plane crosses are split; every other face keeps its corners.
/// [`FaceFrom::solid`] is 0, [`FaceFrom::body`] the index in `bodies`, and a face of the cut has no
/// origin. Each mesh must have its corners joined. An opening that cannot be closed is
/// [`ShapeError::NotClosed`].
pub fn cut(
    bodies: &[&Mesh],
    at: DVec3,
    normal: DVec3,
    task: &TaskContext,
) -> Result<Halves, ShapeError> {
    vulcan_prof::scope!(PLANE, "shape.plane.cut");
    task.check()?;
    let mut all = Mesh::default();
    // For each body, the first of its faces in `all`.
    let mut starts = Vec::with_capacity(bodies.len());
    for body in bodies {
        let base = all.vertices.len() as u32;
        starts.push(all.faces.len() as u32);
        all.vertices.extend_from_slice(&body.vertices);
        let moved = body
            .faces
            .iter()
            .map(|face| face.map(|corner| base + corner));
        all.faces.extend(moved);
    }
    let from = |face: u32| {
        let body = starts.partition_point(|&start| start <= face) - 1;
        FaceFrom {
            solid: 0,
            body: body as u32,
            face: face - starts[body],
        }
    };
    let [this, other] = clip::halves(&all, at, normal, task)?;
    let pieces = |half: clip::Half| {
        let from = half.from.iter().map(|face| face.map(from)).collect();
        sort_shells(half.mesh, from, task)
    };
    Ok(Halves {
        this: pieces(this)?,
        other: pieces(other)?,
    })
}
