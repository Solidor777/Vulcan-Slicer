// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 gittrahan
// Translated from support-fins (MIT)
//! The line of a fin that is drawn by hand: straight as seen from above, its heights those of the
//! model's surface.
//!
//! Source: `drawnLine` of support-fins. Chosen because two places then say the whole fin, and
//! the passes that shape the edge of every fin see to the gap.

use glam::{Vec2, Vec3};

use super::lay::JUMP_MM;
use crate::column::SURFACE_EPSILON_MM;
use crate::placed::Placed;

/// How far apart the points of a drawn line are at most, millimetres.
const STEP_MM: f32 = 0.5;

/// The height of the surface over the plate at `at` that is nearest to the height `near`.
fn surface(placed: &Placed<'_>, at: Vec2, near: f32) -> Option<f32> {
    let mut from = at.extend(0.0);
    let mut nearest: Option<f32> = None;
    while let Some(hit) = placed.raycast(from, Vec3::Z) {
        let z = hit.point.z;
        if nearest.is_none_or(|best| (z - near).abs() < (best - near).abs()) {
            nearest = Some(z);
        }
        from.z = z + SURFACE_EPSILON_MM;
    }
    nearest
}

/// The line from the first of `ends` towards the second, millimetres in plate coordinates: a point
/// at most every 0.5 mm, as high as the surface nearest to the straight way between the two
/// places. It goes as far as the surface goes on, and stops before a step in it of more than
/// 2.5 mm. Both places lie on the surface.
pub fn straight([first, second]: [Vec3; 2], placed: &Placed<'_>) -> Vec<Vec3> {
    let long = first.truncate().distance(second.truncate());
    let steps = (long / STEP_MM).ceil().max(1.0) as usize;
    let mut points = vec![first];
    let mut height = first.z;
    for step in 1..=steps {
        let way = first.lerp(second, step as f32 / steps as f32);
        // A ray at the very edge of a face may miss it, and the second place is known to be there.
        let found = if step == steps {
            Some(way.z)
        } else {
            surface(placed, way.truncate(), way.z)
        };
        let Some(z) = found.filter(|z| (z - height).abs() <= JUMP_MM) else {
            break;
        };
        height = z;
        points.push(way.truncate().extend(z));
    }
    points
}
