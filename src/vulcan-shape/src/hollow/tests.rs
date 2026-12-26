// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for hollowing.

use std::sync::Arc;

use glam::{DAffine3, DVec2, Vec2, Vec3};
use vulcan_geom::outlines::{CutPlan, Outlines, PlateSpot, SolidToCut};
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::weld::join_equal_corners;

use super::*;
use crate::solid::tests::{cuboid, run};

const WALL_MM: f64 = 2.0;

/// The points measured on a cavity.
const POINTS: usize = 5000;

/// The box from the origin to `size`.
fn block(size: Vec3) -> Mesh {
    let half = size / 2.0;
    cuboid(half, [Vec3::X * half.x, Vec3::Y * half.y, Vec3::Z * half.z])
}

/// A ball of `radius` round the origin: an octahedron, its triangles split five times and every
/// corner pushed out to the ball.
fn ball(radius: f32) -> Mesh {
    let mut triangles = Vec::new();
    for x in [Vec3::X, -Vec3::X] {
        for y in [Vec3::Y, -Vec3::Y] {
            for z in [Vec3::Z, -Vec3::Z] {
                let outward = x.cross(y).dot(z) > 0.0;
                triangles.push(if outward { [x, y, z] } else { [y, x, z] });
            }
        }
    }
    for _ in 0..5 {
        triangles = triangles
            .iter()
            .flat_map(|&[a, b, c]| {
                let [ab, bc, ca] = [a + b, b + c, c + a].map(Vec3::normalize);
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    let corners: Vec<Vec3> = triangles.iter().flatten().map(|&at| at * radius).collect();
    let faces = (0..triangles.len() as u32)
        .map(|face| [3 * face, 3 * face + 1, 3 * face + 2])
        .collect();
    let soup = Mesh::new(corners, faces);
    run(move |task| join_equal_corners(&soup, task))
        .expect("not cancelled")
        .mesh
}

fn hollowed(bodies: Vec<Mesh>, size: DVec3) -> Hollowed {
    run(move |task| {
        let bodies: Vec<&Mesh> = bodies.iter().collect();
        hollow(&bodies, size, WALL_MM, task).expect("hollowed")
    })
}

/// The least and most distance from points spread over `cavity` by area to the surface of
/// `model`.
fn wall(model: Mesh, cavity: Mesh) -> (f64, f64) {
    run(move |task| {
        let tree = SurfaceTree::new(&model, task).expect("not cancelled");
        let corners = |face| cavity.corners(face).map(|corner| corner.as_dvec3());
        let areas: Vec<f64> = (0..cavity.faces.len())
            .scan(0.0, |total, face| {
                let [a, b, c] = corners(face);
                *total += (b - a).cross(c - a).length();
                Some(*total)
            })
            .collect();
        let total = *areas.last().expect("a cavity");
        // splitmix64 (Steele, Lea and Flood, 2014), seeded so that every run takes the same
        // points.
        let mut state = 1u64;
        let mut next = move || {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            (z ^ (z >> 31)) as f64 / u64::MAX as f64
        };
        (0..POINTS).fold((f64::INFINITY, 0.0f64), |(least, most), _| {
            let pick = next() * total;
            let face = areas
                .partition_point(|&sum| sum < pick)
                .min(areas.len() - 1);
            let [a, b, c] = corners(face);
            let (mut u, mut v) = (next(), next());
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let point = a + (b - a) * u + (c - a) * v;
            let nearest = tree
                .nearest(&model, point, f64::INFINITY, None, None)
                .expect("a nearest point");
            (
                least.min(nearest.distance_mm),
                most.max(nearest.distance_mm),
            )
        })
    })
}

/// A 30 mm cube with a 15 mm cube cut out of one of its edges.
fn l_shape() -> Mesh {
    let cube = block(Vec3::splat(30.0));
    let half = Vec3::new(15.0, 20.0, 15.0);
    let notch = cuboid(
        Vec3::new(30.0, 15.0, 30.0),
        [Vec3::X * half.x, Vec3::Y * half.y, Vec3::Z * half.z],
    );
    run(move |task| {
        let cube = Solid::of_closed(0, &cube, task).expect("closed");
        let notch = Solid::of_closed(1, &notch, task).expect("closed");
        cube.subtract(&notch, task).expect("a solid").mesh().0
    })
}

#[test]
fn the_wall_is_as_thick_as_asked() {
    for model in [block(Vec3::splat(30.0)), ball(15.0)] {
        let cavity = hollowed(vec![model.clone()], DVec3::ONE).cavity;
        let (least, most) = wall(model, cavity);
        assert!(least >= 2.0 && most <= 2.2, "{least}..{most}");
    }
    // The cavity is round where it passes an inner corner of the outside, and a flat triangle
    // there cuts toward the corner.
    let model = l_shape();
    let cavity = hollowed(vec![model.clone()], DVec3::ONE).cavity;
    let (least, _) = wall(model, cavity);
    assert!(least >= 1.995, "{least}");
    // Round the corners of a hollow the model already has, the cavity is round in two ways at
    // once, where its triangles cut furthest toward the hollow.
    let outer = block(Vec3::splat(30.0));
    let mut old = block(Vec3::splat(6.0));
    for corner in &mut old.vertices {
        *corner += Vec3::splat(12.0);
    }
    for face in &mut old.faces {
        face.swap(1, 2);
    }
    let cavity = hollowed(vec![outer.clone(), old.clone()], DVec3::ONE).cavity;
    let mut model = outer;
    let first = model.vertices.len() as u32;
    model.vertices.extend_from_slice(&old.vertices);
    model.faces.extend(
        old.faces
            .iter()
            .map(|face| face.map(|corner| first + corner)),
    );
    let (least, _) = wall(model, cavity);
    assert!(least >= 1.995, "{least}");
}

#[test]
fn a_model_of_two_overlapping_boxes_is_hollow() {
    let first = block(Vec3::splat(20.0));
    let mut second = first.clone();
    for corner in &mut second.vertices {
        *corner += Vec3::new(10.0, 10.0, 6.0);
    }
    let Hollowed { part, cavity, .. } = hollowed(vec![first, second], DVec3::ONE);
    let (part, _) = part.expect("the boxes are joined");

    let outlines = run(move |task| {
        let solids = [part, cavity]
            .map(|mesh| SolidToCut {
                mesh: Arc::new(mesh),
                shape: DAffine3::IDENTITY,
                places: vec![PlateSpot {
                    turn: 0.0,
                    shift: DVec2::ZERO,
                }],
                skin: None,
            })
            .to_vec();
        CutPlan::new(solids, &[13.0], task)
            .expect("not cancelled")
            .outlines(0)
    });
    // The middle of the overlap is empty, and the wall near a face is not.
    assert_eq!(winding(&outlines, Vec2::new(15.0, 15.0)), 0);
    assert_eq!(winding(&outlines, Vec2::new(1.0, 10.0)), 1);
}

/// How often the rings wind counter-clockwise round `point`.
fn winding(outlines: &Outlines, point: Vec2) -> i32 {
    let mut winding = 0;
    let mut start = 0;
    for &end in &outlines.ring_ends {
        let ring = &outlines.points[start..end as usize];
        start = end as usize;
        for (at, &from) in ring.iter().enumerate() {
            let to = ring[(at + 1) % ring.len()];
            let side = (to - from).perp_dot(point - from);
            if from.y <= point.y && to.y > point.y && side > 0.0 {
                winding += 1;
            } else if from.y > point.y && to.y <= point.y && side < 0.0 {
                winding -= 1;
            }
        }
    }
    winding
}

#[test]
fn a_thin_plate_is_left_alone() {
    let plate = block(Vec3::new(30.0, 30.0, 3.0));
    assert!(hollowed(vec![plate], DVec3::ONE).cavity.is_empty());
}

#[test]
fn a_scaled_model_gets_the_wall_in_plate_millimetres() {
    let cube = block(Vec3::splat(15.0));
    let cavity = hollowed(vec![cube.clone()], DVec3::splat(2.0)).cavity;
    let (least, most) = wall(cube, cavity);
    assert!(least >= 1.0 && most <= 1.1, "{least}..{most}");
}
