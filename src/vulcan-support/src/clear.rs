// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Whether a length of support keeps out of the model.

use glam::{Vec2, Vec3};

use crate::placed::Placed;

/// A segment shorter than this is a joint, not a body: there is nothing to sweep and
/// nothing to hit. Well under any printable feature.
pub(crate) const MIN_BODY_MM: f32 = 1e-4;

/// How many rays the surface of a body is tested with: enough to catch a thin obstacle
/// against the cost of casting them.
const BEAM_RAYS: usize = 8;

/// How far apart the balls filling a beam stand, as a share of their radius: at half a
/// radius their union covers the beam to within 3% of its radius.
const BALL_STEP: f32 = 0.5;

/// The smallest ball a beam is filled with, millimetres: nearer an end than this the
/// ring of rays answers alone.
const SMALLEST_BALL_MM: f32 = 0.05;

/// The solid a length of support sweeps: a cone from `from` to `to` with the air it must
/// keep around itself already added to both radii.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Beam {
    pub from: Vec3,
    pub to: Vec3,
    pub from_radius_mm: f32,
    pub to_radius_mm: f32,
}

impl Beam {
    /// The same beam with `clearance_mm` of air added all round.
    pub fn with_clearance(self, clearance_mm: f32) -> Self {
        Self {
            from_radius_mm: self.from_radius_mm + clearance_mm,
            to_radius_mm: self.to_radius_mm + clearance_mm,
            ..self
        }
    }

    /// The same beam with `along_mm` taken off the `from` end, which is how the head a
    /// tip is planted with is kept out of a test it would always fail.
    pub fn trimmed(self, along_mm: f32) -> Self {
        let offset = self.to - self.from;
        let length = offset.length();
        if length < MIN_BODY_MM || along_mm <= 0.0 {
            return self;
        }
        let fraction = (along_mm / length).min(1.0);
        Self {
            from: self.from + offset * fraction,
            from_radius_mm: self.from_radius_mm
                + (self.to_radius_mm - self.from_radius_mm) * fraction,
            ..self
        }
    }
}

/// Whether `beam` reaches its far end without meeting the model or a wall: on each, a ring of rays
/// down its surface and a row of balls down its axis, kept inside its ends.
pub(crate) fn clear(placed: &Placed, beam: &Beam) -> bool {
    (0..placed.obstacles()).all(|part| {
        placed.clearances.answer(part, beam, || {
            rays_clear(placed, part, beam) && balls_clear(placed, part, beam)
        })
    })
}

/// Whether no face of obstacle `part` comes inside a row of balls filling `beam`, each as wide
/// as the beam where it stands and no wider than its distance to the nearer end.
fn balls_clear(placed: &Placed, part: usize, beam: &Beam) -> bool {
    let offset = beam.to - beam.from;
    let length = offset.length();
    if length < 2.0 * SMALLEST_BALL_MM {
        return true;
    }
    let direction = offset / length;
    let mut found = Vec::new();
    let mut along = SMALLEST_BALL_MM;
    while along <= length - SMALLEST_BALL_MM {
        let wide_at = |at: f32| {
            let share = (at / length).clamp(0.0, 1.0);
            beam.from_radius_mm + (beam.to_radius_mm - beam.from_radius_mm) * share
        };
        // Narrowest over the ball's own length, so it stays inside a tapering beam.
        let wide_mm = wide_at(along);
        let ball_mm = wide_mm
            .min(wide_at(along - wide_mm))
            .min(wide_at(along + wide_mm))
            .min(along)
            .min(length - along);
        if placed.reaches_ball(part, beam.from + direction * along, ball_mm, &mut found) {
            return false;
        }
        along += (ball_mm * BALL_STEP).max(SMALLEST_BALL_MM);
    }
    true
}

/// The ring of rays and the axis ray.
fn rays_clear(placed: &Placed, part: usize, beam: &Beam) -> bool {
    let offset = beam.to - beam.from;
    let length = offset.length();
    if length < MIN_BODY_MM {
        return true;
    }

    let direction = offset / length;
    let (across, along) = direction.any_orthonormal_pair();
    let mut ring = turns(BEAM_RAYS).map(|turn| {
        let out = across * turn.x + along * turn.y;
        (
            beam.from + out * beam.from_radius_mm,
            beam.to + out * beam.to_radius_mm,
        )
    });

    // Only the axis asks past its own end: whether the beam set off inside the solid.
    unobstructed(placed, part, beam.from, beam.to, f32::INFINITY)
        && ring.all(|(from, to)| unobstructed(placed, part, from, to, 0.0))
}

/// Whether the segment `from`..`to` crosses obstacle `part` or, looking `past_mm` beyond its end,
/// starts inside it: a first hit on a back face means it set off in the solid.
fn unobstructed(placed: &Placed, part: usize, from: Vec3, to: Vec3, past_mm: f32) -> bool {
    let offset = to - from;
    let length = offset.length();
    if length < MIN_BODY_MM {
        return true;
    }

    let direction = offset / length;
    // The tolerance is what keeps a beam that ends exactly on a surface, which is how one lands
    // on the model, from reporting its own landing as an obstacle.
    placed
        .raycast_part(part, from, direction, length + MIN_BODY_MM + past_mm)
        .is_none_or(|hit| hit.distance + MIN_BODY_MM >= length && hit.normal.dot(direction) <= 0.0)
}

/// `count` unit vectors evenly round a circle, from +x counter-clockwise. Sine and cosine are
/// worked in `f64` so that every platform rounds them to the same `f32` bits; a single precision
/// `sin_cos` differs by a unit in the last place between them.
pub(crate) fn turns(count: usize) -> impl Iterator<Item = Vec2> {
    (0..count).map(move |step| {
        let (sin, cos) = (std::f64::consts::TAU * step as f64 / count as f64).sin_cos();
        Vec2::new(cos as f32, sin as f32)
    })
}
