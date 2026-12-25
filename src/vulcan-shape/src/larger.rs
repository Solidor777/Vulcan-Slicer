// SPDX-License-Identifier: AGPL-3.0-only
//! Making a cutter larger, so that what it cuts keeps a gap to it on every side.

use manifold_csg::{ExecutionContext, Manifold};
use vulcan_task::TaskContext;

use crate::ShapeError;
use crate::solid::{Solid, cancelling, refusal};

#[cfg(test)]
mod tests;

vulcan_prof::group!(LARGER, "larger");

/// The most faces of a cutter that goes to [`exact`], whose time grows steeply with their number.
pub const EXACT_MOST_FACES: usize = 2_000;

/// How far simplifying may move the cutter's surface, millimetres.
const SIMPLIFY_MM: f64 = 0.01;

/// The segments of a full circle of the ball.
const SEGMENTS: i32 = 32;

/// The least distance from the centre to the flat faces of a ball of radius 1 and [`SEGMENTS`]
/// segments.
const FLAT_REACH: f64 = 0.986869;

/// A cutter made larger.
pub struct Larger {
    /// The larger cutter. All its faces come from one body, numbered as its own mesh has them.
    pub solid: Solid,
    /// How much further than asked it may reach, millimetres.
    pub over_mm: f64,
}

/// `cutter` made larger by `by_mm` millimetres: every point of the result's surface is at least
/// that far from it. The result's faces carry `tag`.
///
/// It is the Minkowski sum of the cutter and a ball (Lozano-Pérez, "Spatial Planning: A
/// Configuration Space Approach", 1983), as the Manifold library computes it. Chosen because
/// outside corners come out round, so the gap is the same in every direction, floors and ceilings
/// included. The cutter is first simplified, which spares time, and the ball is larger by what that
/// may take away and large enough for its flat faces to reach the distance.
pub fn exact(
    tag: u32,
    cutter: &Solid,
    by_mm: f64,
    task: &TaskContext,
) -> Result<Larger, ShapeError> {
    vulcan_prof::scope!(LARGER, "shape.larger");
    task.check()?;
    let radius = (by_mm + SIMPLIFY_MM) / FLAT_REACH;
    let ball = Manifold::sphere(radius, SEGMENTS);
    let context = ExecutionContext::new();
    // The sum runs as it is called, and stops through the context of its input.
    let input = cutter.manifold.simplify(SIMPLIFY_MM).with_context(&context);
    let sum = cancelling(task, &context, || input.minkowski_sum(&ball));
    task.check()?;
    sum.status().map_err(refusal)?;
    // The sum names no source for its triangles, so its surface goes in again as a body of its own.
    let (mesh, _) = Solid::new(sum, Vec::new(), task)?.mesh();
    Ok(Larger {
        solid: Solid::of_closed(tag, &mesh, task)?,
        over_mm: radius + SIMPLIFY_MM - by_mm,
    })
}
