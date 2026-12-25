// SPDX-License-Identifier: AGPL-3.0-only
//! The outlines of solids at a set of heights: the closed rings in which each horizontal cut
//! runs through them.
//!
//! Source: PrusaSlicer's triangle mesh slicer, translated. Each triangle gives a line segment at
//! each height it crosses, and the segments are chained into rings by the corners and edges they
//! share. Chosen because it also closes the small gaps of broken meshes. Triangles are found by
//! the height first, so that one cut is made on its own and costs only the triangles that cross it.

mod lines;
mod rings;

use std::sync::Arc;

use glam::{DAffine3, DVec2, I64Vec2, Vec2, Vec3};
use vulcan_task::{Cancelled, TaskContext};

use crate::Mesh;
use lines::{millimetres, slice_facet};
use rings::make_loops;

#[cfg(test)]
mod tests;

vulcan_prof::group!(SLICE, "slice");

/// The corners or triangles one piece of a parallel loop takes.
const PIECE: usize = 4096;

/// A solid to cut and where its copies stand.
#[derive(Debug, Clone)]
pub struct SolidToCut {
    /// The closed mesh, in its own coordinates.
    pub mesh: Arc<Mesh>,
    /// Takes the mesh's coordinates to millimetres: tilt, scale and height. Its determinant is
    /// positive, so that the triangles stay wound outwards.
    pub shape: DAffine3,
    /// Where each copy stands. The solid is cut once for all of them.
    pub places: Vec<PlateSpot>,
}

/// Where one copy stands on the plate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlateSpot {
    /// The turn about the vertical through the origin, radians. It is applied first.
    pub turn: f64,
    /// The shift after the turn, millimetres.
    pub shift: DVec2,
}

/// The closed rings of one cut, in millimetres, not joined with each other. Each runs with the
/// solid on its left, so a place is solid when the rings around it wind round it more than zero
/// times.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outlines {
    /// The corners of all rings, ring after ring, millimetres. The first corner of a ring is not
    /// repeated at its end.
    pub points: Vec<Vec2>,
    /// For each ring, the index in `points` one past its last corner.
    pub ring_ends: Vec<u32>,
    /// The gaps that straight lines closed in these rings.
    pub closed_gaps: Vec<ClosedGap>,
}

/// A straight line of a ring that stands where the mesh has a gap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosedGap {
    /// The index of the solid.
    pub solid: usize,
    /// The index of the copy among the solid's places.
    pub place: usize,
    /// One end of the line, millimetres.
    pub from: Vec2,
    /// The other end of the line, millimetres.
    pub to: Vec2,
}

/// A solid ready to be cut.
#[derive(Debug)]
struct Planned {
    mesh: Arc<Mesh>,
    /// The mesh's corners in millimetres, shaped.
    corners: Vec<Vec3>,
    places: Vec<PlateSpot>,
    /// The triangles that cross height `i` are `faces[starts[i]..starts[i + 1]]`.
    starts: Vec<usize>,
    faces: Vec<u32>,
}

/// Solids prepared for cutting at a set of heights. It owns what it needs, so it can be kept and
/// asked for one cut at a time, from any number of threads at once.
#[derive(Debug)]
pub struct CutPlan {
    solids: Vec<Planned>,
    heights: Vec<f32>,
}

impl CutPlan {
    /// Prepares `solids` for cuts at `heights`, which are in millimetres and rising.
    pub fn new(
        solids: Vec<SolidToCut>,
        heights: &[f32],
        task: &TaskContext,
    ) -> Result<CutPlan, Cancelled> {
        vulcan_prof::scope!(SLICE, "plan");
        let solids = solids
            .into_iter()
            .map(|solid| plan(solid, heights, task))
            .collect::<Result<_, _>>()?;
        Ok(CutPlan {
            solids,
            heights: heights.to_vec(),
        })
    }

    /// The rings at height number `cut`, which must be in range.
    ///
    /// A cut through the top of a solid gives its ring, a cut through its bottom none, so that
    /// a corner or a level edge exactly on a cut counts once.
    pub fn outlines(&self, cut: usize) -> Outlines {
        vulcan_prof::scope!(SLICE, "outlines");
        let height = self.heights[cut];
        let mut outlines = Outlines::default();
        for (solid, planned) in self.solids.iter().enumerate() {
            let crossing = &planned.faces[planned.starts[cut]..planned.starts[cut + 1]];
            let lines: Vec<_> = crossing
                .iter()
                .filter_map(|&face| {
                    let indices = planned.mesh.faces[face as usize];
                    let corners = indices.map(|corner| planned.corners[corner as usize]);
                    slice_facet(height, corners, indices)
                })
                .collect();
            let loops = make_loops(&lines);
            for (place, spot) in planned.places.iter().enumerate() {
                let turn = DVec2::from_angle(spot.turn);
                let stand =
                    |point: I64Vec2| (turn.rotate(millimetres(point)) + spot.shift).as_vec2();
                for ring in &loops.rings {
                    outlines
                        .points
                        .extend(ring.iter().map(|&point| stand(point)));
                    outlines.ring_ends.push(outlines.points.len() as u32);
                }
                outlines
                    .closed_gaps
                    .extend(loops.gaps.iter().map(|&[from, to]| ClosedGap {
                        solid,
                        place,
                        from: stand(from),
                        to: stand(to),
                    }));
            }
        }
        outlines
    }
}

/// Shapes the corners of `solid` and lists the triangles that cross each height.
fn plan(solid: SolidToCut, heights: &[f32], task: &TaskContext) -> Result<Planned, Cancelled> {
    let SolidToCut {
        mesh,
        shape,
        places,
    } = solid;
    let corners = task
        .map_chunks(&mesh.vertices, PIECE, |_, part| {
            part.iter()
                .map(|corner| shape.transform_point3(corner.as_dvec3()).as_vec3())
                .collect::<Vec<_>>()
        })?
        .concat();
    // For each triangle, the heights from its lowest corner to its highest. A level triangle
    // gives no line: the upright ones next to it give its edges.
    let spans = task.map_chunks(&mesh.faces, PIECE, |_, part| {
        part.iter()
            .map(|face| {
                let [a, b, c] = face.map(|corner| corners[corner as usize].z);
                let (low, high) = (a.min(b).min(c), a.max(b).max(c));
                let first = heights.partition_point(|&height| height < low);
                let past = if low == high {
                    first
                } else {
                    heights.partition_point(|&height| height <= high)
                };
                first..past
            })
            .collect::<Vec<_>>()
    })?;

    let mut starts = vec![0usize; heights.len() + 1];
    for part in &spans {
        task.check()?;
        for span in part {
            for cut in span.clone() {
                starts[cut + 1] += 1;
            }
        }
    }
    for cut in 0..heights.len() {
        starts[cut + 1] += starts[cut];
    }
    let mut next = starts.clone();
    let mut faces = vec![0u32; starts[heights.len()]];
    let mut face = 0u32;
    for part in spans {
        task.check()?;
        for span in part {
            for cut in span {
                faces[next[cut]] = face;
                next[cut] += 1;
            }
            face += 1;
        }
    }
    Ok(Planned {
        mesh,
        corners,
        places,
        starts,
        faces,
    })
}
