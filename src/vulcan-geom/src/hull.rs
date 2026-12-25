// SPDX-License-Identifier: AGPL-3.0-only
//! The convex hull of a mesh, the flat areas of it that a model can rest on, and the convex
//! hull of points in a plane.
//!
//! The hull is `parry3d`'s. The flat areas are translated from PrusaSlicer's "place on face"
//! planes: a model can only rest on a face of its hull, and its limits leave out areas too
//! small or too pointed to stand on.

use std::collections::HashMap;

use glam::{DAffine3, DQuat, DVec2, DVec3, Vec2, Vec3};
use parry3d::math::Vector;
use parry3d::transformation::try_convex_hull;

use crate::{Box3, Mesh};

#[cfg(test)]
mod tests;

/// Faces whose unit normals differ by less than this on every axis belong to one area.
const SAME_NORMAL: f64 = 0.001;
/// The smallest area a model is offered to rest on, mm².
const SMALLEST_AREA_MM2: f64 = 5.0;
/// The sharpest corner an offered area may have, degrees.
const SHARPEST_CORNER_DEGREES: f64 = 10.0;
/// How far the outline stands off the hull, so that drawing it does not flicker, mm.
const OUTLINE_LIFT_MM: f64 = 0.1;

/// The shape of a sheet stretched round a mesh, in the mesh's coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Hull {
    /// The corners, millimetres.
    pub points: Vec<Vec3>,
    /// The triangles, each three indices into `points`, counter-clockwise seen from outside.
    pub faces: Vec<[u32; 3]>,
}

/// The convex hull of the corners of `mesh`. Where `parry3d` fails on them, the hull is every
/// corner and no face: its box is right and it offers no area.
pub fn convex_hull(mesh: &Mesh) -> Hull {
    let corners: Vec<Vector> = (mesh.vertices.iter())
        .map(|corner| Vector::from_array(corner.to_array()))
        .collect();
    match try_convex_hull(&corners) {
        Ok((points, faces)) => Hull {
            points: (points.iter())
                .map(|point| Vec3::from_array(point.to_array()))
                .collect(),
            faces,
        },
        Err(_) => Hull {
            points: mesh.vertices.clone(),
            faces: Vec::new(),
        },
    }
}

impl Hull {
    /// The box around the hull after `placement`, or `None` for a hull without corners.
    pub fn bounds(&self, placement: &DAffine3) -> Option<Box3> {
        Box3::of((self.points.iter()).map(|point| placement.transform_point3(point.as_dvec3())))
    }
}

/// The convex polygon round `points`, counter-clockwise, with no point on a straight side.
/// Points that all lie on one line give the two ends of it.
pub fn flat_hull(points: &[Vec2]) -> Vec<Vec2> {
    // Adding zero turns -0 into 0, which `outer_polygon` sorts as one value.
    let points = (points.iter())
        .map(|point| (point.as_dvec2() + DVec2::ZERO).extend(0.0))
        .collect();
    (outer_polygon(points).into_iter())
        .map(|point| point.truncate().as_vec2())
        .collect()
}

/// A flat part of a hull that a model can rest on.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatArea {
    /// The unit normal, pointing out of the model.
    pub normal: DVec3,
    /// A convex outline with rounded corners, drawn slightly inside the area and 0.1 mm off it,
    /// counter-clockwise seen from outside, millimetres.
    pub outline: Vec<DVec3>,
    /// The size of the whole area, mm².
    pub area_mm2: f64,
}

/// The flat areas of `hull` after `shape`, largest first, in the coordinates `shape` gives.
/// Areas under 5 mm² or with a corner sharper than 10 degrees are left out.
///
/// Source: PrusaSlicer's `calculate_planes`.
pub fn flat_areas(hull: &Hull, shape: &DAffine3) -> Vec<FlatArea> {
    let normals: Vec<DVec3> = (hull.faces.iter())
        .map(|face| {
            let [a, b, c] = face.map(|corner| hull.points[corner as usize].as_dvec3());
            (b - a).cross(c - a).normalize_or_zero()
        })
        .collect();
    // The inverse transpose keeps a normal outward when the shape mirrors or stretches.
    let turn_normal = shape.matrix3.inverse().transpose();
    let mut areas: Vec<FlatArea> = patches(&hull.faces, &normals)
        .into_iter()
        .filter_map(|faces| {
            let normal = (turn_normal * normals[faces[0]]).normalize_or_zero();
            if normal == DVec3::ZERO {
                return None;
            }
            let upright = DQuat::from_rotation_arc(normal, DVec3::Z);
            let corners = (faces.iter())
                .flat_map(|&face| hull.faces[face])
                .map(|corner| hull.points[corner as usize].as_dvec3())
                .map(|corner| upright * shape.transform_point3(corner))
                .collect();
            let polygon = outer_polygon(corners);
            let area_mm2 = area(&polygon);
            if area_mm2 < SMALLEST_AREA_MM2 || has_sharp_corner(&polygon) {
                return None;
            }
            let lift = DVec3::Z * OUTLINE_LIFT_MM;
            let outline = (rounded_inside(&polygon).into_iter())
                .map(|point| upright.inverse() * (point + lift))
                .collect();
            Some(FlatArea {
                normal,
                outline,
                area_mm2,
            })
        })
        .collect();
    areas.sort_by(|one, other| other.area_mm2.total_cmp(&one.area_mm2));
    areas
}

/// The faces grouped into runs of neighbours that share the normal of their first face.
fn patches(faces: &[[u32; 3]], normals: &[DVec3]) -> Vec<Vec<usize>> {
    let edges = |[a, b, c]: [u32; 3]| [(a, b), (b, c), (c, a)];
    // Each directed edge, and the face that runs along it: a neighbour runs the other way.
    let along: HashMap<(u32, u32), usize> = (faces.iter().enumerate())
        .flat_map(|(face, &corners)| edges(corners).map(|edge| (edge, face)))
        .collect();
    let mut taken = vec![false; faces.len()];
    let mut patches = Vec::new();
    for seed in 0..faces.len() {
        if std::mem::replace(&mut taken[seed], true) {
            continue;
        }
        let mut patch = vec![seed];
        let mut next = 0;
        while next < patch.len() {
            for (from, to) in edges(faces[patch[next]]) {
                if let Some(&other) = along.get(&(to, from))
                    && !taken[other]
                    && (normals[other] - normals[seed]).abs().max_element() < SAME_NORMAL
                {
                    taken[other] = true;
                    patch.push(other);
                }
            }
            next += 1;
        }
        patches.push(patch);
    }
    patches
}

/// The convex polygon round `points` as seen from above, counter-clockwise.
///
/// Source: A. M. Andrew, "Another efficient algorithm for convex hulls in two dimensions",
/// 1979. `parry3d` offers its own only to 2D builds.
fn outer_polygon(mut points: Vec<DVec3>) -> Vec<DVec3> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup_by(|a, b| a.truncate() == b.truncate());
    if points.len() < 3 {
        return points;
    }
    let chain = |points: &mut dyn Iterator<Item = &DVec3>| {
        let mut chain: Vec<DVec3> = Vec::new();
        for &point in points {
            while let [.., before, last] = chain[..]
                && (last - before)
                    .truncate()
                    .perp_dot((point - before).truncate())
                    <= 0.0
            {
                chain.pop();
            }
            chain.push(point);
        }
        // The last point starts the other chain.
        chain.pop();
        chain
    };
    let mut polygon = chain(&mut points.iter());
    polygon.extend(chain(&mut points.iter().rev()));
    polygon
}

/// The area of a polygon as seen from above.
fn area(polygon: &[DVec3]) -> f64 {
    let next = polygon.iter().cycle().skip(1);
    let twice: f64 = (polygon.iter().zip(next))
        .map(|(a, b)| a.truncate().perp_dot(b.truncate()))
        .sum();
    twice.abs() / 2.0
}

fn has_sharp_corner(polygon: &[DVec3]) -> bool {
    let limit = SHARPEST_CORNER_DEGREES.to_radians().cos();
    let count = polygon.len();
    (0..count).any(|at| {
        let before = polygon[(at + count - 1) % count] - polygon[at];
        let after = polygon[(at + 1) % count] - polygon[at];
        before.normalize().dot(after.normalize()) > limit
    })
}

/// `polygon` drawn a tenth of the way towards its middle, with its corners rounded: it stays
/// clear of the edges of the model.
///
/// Source: PrusaSlicer's `shrink_polygon`.
fn rounded_inside(polygon: &[DVec3]) -> Vec<DVec3> {
    /// The points added on each half of an edge.
    const STEPS: usize = 10;
    /// How far a corner moves towards its neighbours in each step.
    const PULL: f64 = 0.2;

    let count = polygon.len();
    let middle = polygon.iter().sum::<DVec3>() / count as f64;
    let span = 2 * STEPS;
    let total = span * count;
    let mut points = vec![DVec3::ZERO; total];
    for (at, &corner) in polygon.iter().enumerate() {
        points[at * span] = corner * 0.9 + middle * 0.1;
    }
    // The points next to each corner, before and after it, which close in on it step by step.
    let mut near: Vec<(usize, usize)> = (0..count)
        .map(|at| ((at * span + total - STEPS) % total, at * span + STEPS))
        .collect();
    for step in 0..STEPS {
        for (at, &(before, after)) in near.iter().enumerate() {
            let corner = points[at * span];
            if step == 0 {
                points[after] = (corner + points[(at + 1) % count * span]) * 0.5;
            } else {
                // The neighbours are not always taken in the middle.
                let share = 0.2 + 0.3 / (STEPS - 1) as f64 * step as f64;
                points[before] = corner * share + points[before - 1] * (1.0 - share);
                points[after] = corner * share + points[after + 1] * (1.0 - share);
            }
        }
        for (at, (before, after)) in near.iter_mut().enumerate() {
            points[at * span] = points[at * span] * (1.0 - PULL)
                + (points[*before] + points[*after]) * (PULL * 0.5);
            *before += 1;
            *after -= 1;
        }
    }
    points
}
