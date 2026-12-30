// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The room the model and the walls beside it leave round the foot of a support.

use glam::{Vec2, Vec3};

use crate::column::SURFACE_EPSILON_MM;
use crate::placed::Placed;
use crate::profile::SupportProfile;
use crate::tree::{PAD_SECTORS, PadCut};

/// How many heights through the pad the model is looked for at: its sole, its middle and
/// its top, since a part standing on the plate may lean in over it.
const PAD_HEIGHTS: usize = 3;

/// The least a pad may be cut back to beyond what stands in it, mm, so the cut never
/// bares the flare or the trunk.
const PAD_LEFT_MM: f32 = 0.05;

fn sector_angle() -> f32 {
    std::f32::consts::TAU / PAD_SECTORS as f32
}

/// The pad at `base` cut back to keep its clearance from the model beside it, or `None` where
/// the model leaves no room past `inside_mm` (flare and trunk) or does not reach it.
pub(crate) fn pad_cut(
    placed: &Placed,
    base: Vec3,
    inside_mm: f32,
    profile: &SupportProfile,
) -> Option<PadCut> {
    let rim_mm = profile.base_radius_mm();
    let reach_mm = room_round(placed, base, profile);
    let least_mm = reach_mm.iter().copied().fold(rim_mm, f32::min);
    (least_mm >= inside_mm + PAD_LEFT_MM && least_mm < rim_mm).then_some(PadCut { reach_mm })
}

/// How far a pad standing at `base` reaches in each sector before it comes within its
/// clearance of the model, capped at its radius, mm: each sector's edges and middle.
fn room_round(placed: &Placed, base: Vec3, profile: &SupportProfile) -> [f32; PAD_SECTORS] {
    (0..placed.obstacles()).fold([profile.base_radius_mm(); PAD_SECTORS], |room, part| {
        let beside = placed
            .clearances
            .pad_room(part, pad_key(base, profile), || {
                looked_round(placed, part, base, profile)
            });
        std::array::from_fn(|sector| room[sector].min(beside[sector]))
    })
}

/// [`room_round`] looked for afresh.
fn looked_round(
    placed: &Placed,
    part: usize,
    base: Vec3,
    profile: &SupportProfile,
) -> [f32; PAD_SECTORS] {
    let rim_mm = profile.base_radius_mm();
    let sole = Sole::at(placed, part, base, profile);
    let room: [f32; LOOKS] =
        std::array::from_fn(|look| sole.room_towards(placed, look_angle(look), profile));
    std::array::from_fn(|sector| {
        // A sector's edges are its neighbours' too: looked along once, read by both.
        let middle = 2 * sector;
        [middle + LOOKS - 1, middle, middle + 1]
            .map(|look| room[look % LOOKS])
            .into_iter()
            .fold(rim_mm, f32::min)
    })
}

/// Whether a pad standing at `base` keeps its clearance from the model all round, asked
/// the way [`room_round`] is and stopping at the first look that finds the model.
pub(crate) fn pad_clear(placed: &Placed, base: Vec3, profile: &SupportProfile) -> bool {
    (0..placed.obstacles()).all(|part| {
        placed
            .clearances
            .pad_clear(part, pad_key(base, profile), || {
                looked_clear(placed, part, base, profile)
            })
    })
}

/// [`pad_clear`] looked for afresh.
fn looked_clear(placed: &Placed, part: usize, base: Vec3, profile: &SupportProfile) -> bool {
    let rim_mm = profile.base_radius_mm();
    let sole = Sole::at(placed, part, base, profile);
    (0..LOOKS).all(|look| sole.room_towards(placed, look_angle(look), profile) >= rim_mm)
}

/// What a pad's look depends on besides the model, as bits: what [`Sole::at`] and
/// [`Sole::room_towards`] read, so a look is kept under all of it.
pub(crate) type PadKey = [u32; 6];

fn pad_key(base: Vec3, profile: &SupportProfile) -> PadKey {
    [
        base.x.to_bits(),
        base.y.to_bits(),
        base.z.to_bits(),
        profile.base_radius_mm().to_bits(),
        profile.size.foot_height_mm.to_bits(),
        profile.size.distance_mm.to_bits(),
    ]
}

/// How many directions a pad is looked along: each sector's middle and the edge it shares
/// with the next, so nothing between two looks pokes far into the pad.
const LOOKS: usize = 2 * PAD_SECTORS;

/// The direction of look `look`, radians from +x: even ones a sector's middle, odd ones an edge.
fn look_angle(look: usize) -> f32 {
    look as f32 * sector_angle() / 2.0
}

/// A pad at `base` looked out from at each of [`PAD_HEIGHTS`] through it; looks reach no further
/// than the pad, and whether a height starts inside the model is asked once by an unbounded ray.
struct Sole {
    part: usize,
    base: Vec3,
    up_mm: [f32; PAD_HEIGHTS],
    inside: [bool; PAD_HEIGHTS],
}

impl Sole {
    fn at(placed: &Placed, part: usize, base: Vec3, profile: &SupportProfile) -> Self {
        let height_mm = profile.size.foot_height_mm;
        let up_mm = std::array::from_fn(|step| {
            SURFACE_EPSILON_MM
                + (height_mm - SURFACE_EPSILON_MM) * step as f32 / (PAD_HEIGHTS - 1) as f32
        });
        let inside = up_mm.map(|up_mm| {
            placed
                .raycast_part(part, base + Vec3::Z * up_mm, Vec3::X, f32::INFINITY)
                .is_some_and(|hit| hit.normal.dot(Vec3::X) > 0.0)
        });
        Self {
            part,
            base,
            up_mm,
            inside,
        }
    }

    /// How far the pad reaches towards `angle` before coming within clearance of the model at any
    /// height, capped at its radius, mm; looked for out from its middle so an inner toe is found.
    fn room_towards(&self, placed: &Placed, angle: f32, profile: &SupportProfile) -> f32 {
        let rim_mm = profile.base_radius_mm();
        let out = Vec2::new(angle.cos(), angle.sin()).extend(0.0);
        let reach_mm = rim_mm + profile.size.distance_mm;
        self.up_mm
            .iter()
            .zip(self.inside)
            .map(|(up_mm, inside)| {
                let from = self.base + Vec3::Z * *up_mm;
                match placed.raycast_part(self.part, from, out, reach_mm) {
                    // Set off inside the model: there is no pad here at all.
                    Some(hit) if hit.normal.dot(out) > 0.0 => 0.0,
                    Some(hit) => hit.distance - profile.size.distance_mm,
                    None if inside => 0.0,
                    None => rim_mm,
                }
            })
            .fold(rim_mm, f32::min)
    }
}
