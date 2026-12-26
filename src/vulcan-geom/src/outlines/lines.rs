// SPDX-License-Identifier: AGPL-3.0-only
//! The line segment in which a horizontal cut runs through one triangle.
//!
//! Source: PrusaSlicer's `slice_facet`, translated. Each end of a segment names the mesh corner
//! or edge it lies on, so that segments are chained by the mesh's own joins rather than by
//! comparing positions.

use glam::{DVec2, I64Vec2, Vec3};

/// The grid the ends of segments are rounded to: points per millimetre. PrusaSlicer's, one
/// nanometre.
const PER_MILLIMETRE: f64 = 1e6;

/// What of the mesh an end of a segment lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Place {
    /// A corner of the mesh.
    Corner(u32),
    /// An edge of the mesh, as its two corners, the lower index first.
    Edge(u32, u32),
}

/// A segment of an outline, with the solid on its left.
#[derive(Debug, Clone, Copy)]
pub(super) struct Segment<S = ()> {
    /// The start, on the grid.
    pub(super) a: I64Vec2,
    /// The end, on the grid.
    pub(super) b: I64Vec2,
    pub(super) a_on: Place,
    pub(super) b_on: Place,
    /// What the rings keep of the side this segment becomes: nothing, or the triangle it came
    /// from.
    pub(super) side: S,
}

impl Segment {
    /// The same segment, keeping `side`.
    pub(super) fn with_side<S>(self, side: S) -> Segment<S> {
        Segment {
            a: self.a,
            b: self.b,
            a_on: self.a_on,
            b_on: self.b_on,
            side,
        }
    }
}

/// A point of the grid in millimetres.
pub(super) fn millimetres(point: I64Vec2) -> DVec2 {
    point.as_dvec2() / PER_MILLIMETRE
}

/// The nearest point of the grid to a point in millimetres.
fn on_grid(point: DVec2) -> I64Vec2 {
    (point * PER_MILLIMETRE + 0.5).floor().as_i64vec2()
}

fn flat(corner: Vec3) -> DVec2 {
    corner.truncate().as_dvec2()
}

/// The segment of the triangle with `corners`, numbered `indices` in the mesh, at `height`. The
/// triangle must not be level.
///
/// A level edge on the cut belongs to the triangle below it only: the triangle whose third corner
/// is above gives nothing.
pub(super) fn slice_facet(height: f32, corners: [Vec3; 3], indices: [u32; 3]) -> Option<Segment> {
    // Starting at the lowest corner gives every segment the same direction.
    let [first, second, third] = corners.map(|corner| corner.z);
    let low = first.min(second).min(third);
    let lowest = if second == low {
        1
    } else if third == low {
        2
    } else {
        0
    };

    let mut points = [(I64Vec2::ZERO, Place::Corner(0)); 3];
    let mut count = 0;
    let mut touched = None;
    for step in 0..3 {
        let from = (lowest + step) % 3;
        let to = (from + 1) % 3;
        let (mut a, mut b) = (corners[from], corners[to]);
        let (mut a_id, mut b_id) = (indices[from], indices[to]);
        if a.z == height && b.z == height {
            if !corners.iter().any(|corner| corner.z < height) {
                return None;
            }
            return Some(Segment {
                a: on_grid(flat(b)),
                b: on_grid(flat(a)),
                a_on: Place::Corner(b_id),
                b_on: Place::Corner(a_id),
                side: (),
            });
        }
        if a.z == height || b.z == height {
            let (corner, id) = if a.z == height { (a, a_id) } else { (b, b_id) };
            // Both edges at a corner on the cut name it, and it counts once.
            if touched != Some(id) {
                touched = Some(id);
                points[count] = (on_grid(flat(corner)), Place::Corner(id));
                count += 1;
            }
        } else if (a.z < height && b.z > height) || (b.z < height && a.z > height) {
            // The same order for both triangles of the edge gives both the same point.
            if a_id > b_id {
                std::mem::swap(&mut a_id, &mut b_id);
                std::mem::swap(&mut a, &mut b);
            }
            let t = (f64::from(height) - f64::from(a.z)) / (f64::from(b.z) - f64::from(a.z));
            let point = flat(a).lerp(flat(b), t.clamp(0.0, 1.0));
            points[count] = (on_grid(point), Place::Edge(a_id, b_id));
            count += 1;
        }
    }
    (count == 2).then(|| Segment {
        a: points[1].0,
        b: points[0].0,
        a_on: points[1].1,
        b_on: points[0].1,
        side: (),
    })
}
