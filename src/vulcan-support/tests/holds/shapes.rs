// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 gittrahan
// Translated from support-fins (MIT)
//! The five models the fins are checked on, each standing on the plate: the test shapes of
//! support-fins (`prototype/stress/gen.py`), turned so that each has an overhang and made smaller
//! so that the checks are quick. The ramp is mirrored, which puts its slope underneath.

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};
use vulcan_geom::Mesh;

/// The prism over the polygon of `points`, given as x and z, anticlockwise seen with x to the
/// right and z up, from y = 0 to `long`. `triangles` cover the polygon, wound as it is.
fn prism(points: &[[f32; 2]], triangles: &[[u32; 3]], long: f32) -> Mesh {
    let count = points.len() as u32;
    let corners = [0.0, long]
        .iter()
        .flat_map(|&y| points.iter().map(move |&[x, z]| Vec3::new(x, y, z)))
        .collect();
    let mut faces = Vec::new();
    for &[a, b, c] in triangles {
        faces.push([a, b, c]);
        faces.push([a + count, c + count, b + count]);
    }
    for a in 0..count {
        let b = (a + 1) % count;
        faces.push([a, a + count, b + count]);
        faces.push([a, b + count, b]);
    }
    Mesh::new(corners, faces)
}

/// A thin tongue 1 mm over the plate that reaches 44 mm out of a wall, 40 mm wide.
pub fn low_ledge() -> Mesh {
    prism(
        &[
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 1.0],
            [50.0, 1.0],
            [50.0, 2.4],
            [0.0, 2.4],
        ],
        &[[0, 1, 2], [0, 2, 5], [2, 3, 4], [2, 4, 5]],
        40.0,
    )
}

/// A wedge whose underside rises 32 mm over 72 mm, 24 mm wide.
pub fn ramp() -> Mesh {
    prism(
        &[
            [0.0, 0.0],
            [8.0, 0.0],
            [80.0, 32.0],
            [80.0, 40.0],
            [0.0, 40.0],
        ],
        &[[0, 1, 2], [0, 2, 3], [0, 3, 4]],
        24.0,
    )
}

/// The closed surface of `rings` rings of `round` corners each, one ring after the other: each
/// ring joins the next, and the last joins the first. The faces look outwards when the way from
/// ring to ring crossed with the way round a ring does.
fn looped(corners: Vec<Vec3>, rings: u32, round: u32) -> Mesh {
    let mut faces = Vec::new();
    for ring in 0..rings {
        for at in 0..round {
            let here = |ring: u32, at: u32| (ring % rings) * round + at % round;
            let [a, b] = [here(ring, at), here(ring, at + 1)];
            let [c, d] = [here(ring + 1, at + 1), here(ring + 1, at)];
            faces.push([a, c, b]);
            faces.push([a, d, c]);
        }
    }
    Mesh::new(corners, faces)
}

/// The ball of radius 14 mm, with corners all but on the planes of the axes.
pub fn ball() -> Mesh {
    const RADIUS: f32 = 14.0;
    const BANDS: u32 = 32;
    const SLICES: u32 = 64;
    let mut corners = Vec::new();
    for band in 0..=BANDS {
        let (sin, cos) = (PI * band as f32 / BANDS as f32).sin_cos();
        for slice in 0..SLICES {
            let (y, x) = (TAU * slice as f32 / SLICES as f32).sin_cos();
            corners.push(Vec3::new(sin * x, sin * y, 1.0 - cos) * RADIUS);
        }
    }
    let mut faces = Vec::new();
    for band in 0..BANDS {
        for slice in 0..SLICES {
            // Each pole is one corner, so that the ball is closed there.
            let at = |band: u32, slice: u32| {
                let pole = band == 0 || band == BANDS;
                band * SLICES + if pole { 0 } else { slice % SLICES }
            };
            let [a, b] = [at(band, slice), at(band, slice + 1)];
            let [c, d] = [at(band + 1, slice + 1), at(band + 1, slice)];
            // The bands at the poles are triangles.
            if band > 0 {
                faces.push([a, b, c]);
            }
            if band + 1 < BANDS {
                faces.push([a, c, d]);
            }
        }
    }
    Mesh::new(corners, faces)
}

/// A tube 34 mm long lying along x, 8 mm and 13 mm in radius inside and out.
pub fn lying_tube() -> Mesh {
    const AROUND: u32 = 32;
    let profile = [[0.0, 8.0], [0.0, 13.0], [34.0, 13.0], [34.0, 8.0]];
    let corners = (0..AROUND)
        .flat_map(|step| {
            let turn = Vec2::from_angle(TAU * step as f32 / AROUND as f32);
            profile.map(|[x, radius]| Vec3::new(x, turn.x * radius, turn.y * radius + 13.0))
        })
        .collect();
    looped(corners, AROUND, profile.len() as u32)
}

/// A ring lying flat, 15 mm in radius to the middle of its round section of 5 mm radius.
pub fn lying_ring() -> Mesh {
    const AROUND: u32 = 40;
    const SECTION: u32 = 20;
    let corners = (0..AROUND)
        .flat_map(|step| {
            let turn = Vec2::from_angle(TAU * step as f32 / AROUND as f32);
            (0..SECTION).map(move |corner| {
                let section = Vec2::from_angle(TAU * corner as f32 / SECTION as f32);
                (turn * (15.0 + 5.0 * section.x)).extend(5.0 * (1.0 + section.y))
            })
        })
        .collect();
    looped(corners, AROUND, SECTION)
}
