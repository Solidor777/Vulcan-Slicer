// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! What a trunk stands on: the flare, the foot on the plate and the tip on the model.

use glam::Vec3;

use super::Style;
use super::tube::{RING_EPSILON_MM, Ring, Tube, push};
use crate::profile::{FLARE_DIAMETER_MM, SIDES, SupportProfile};
use crate::set::Raft;
use crate::tree::{PAD_SECTORS, SupportTree};

/// How far the foot's wall drops and pulls in at the plate, mm: forty-five degrees off it, over
/// the whole height of the foot, so that a blade gets under its rim.
pub(crate) fn foot_bevel_mm(profile: &SupportProfile) -> f32 {
    profile.size.foot_height_mm
}

/// How far a trunk reaches into the foot under it, as a fraction of the foot's height: enough
/// to overlap, not enough to show through the bottom of the foot.
pub(super) const FOOT_BITE: f32 = 0.5;

/// Closes a trunk standing on the model with its tip upside down; `length` runs from the root
/// to the sunk end.
pub(super) fn foot_tip(rings: &mut Vec<Ring>, length: f32, body_mm: f32, profile: &SupportProfile) {
    let taper_mm = profile.size.head_mm.min(length);
    push(rings, length - taper_mm, body_mm);
    push(rings, length, profile.contact_radius_mm().min(body_mm));
}

/// How wide the trunk is where it meets what it stands on, millimetres: its own width on
/// the model, where it ends in a tip like any branch.
pub(super) fn trunk_base_mm(tree: &SupportTree, profile: &SupportProfile, style: Style) -> f32 {
    let root = tree.root();
    if tree.landing().on_model {
        return style.body_radius_mm(root.radius_mm);
    }
    let height = (root.position - trunk_bottom(tree, profile)).length();
    let base = profile.trunk_base_radius_mm(height, tree.tip_count());
    style.body_radius_mm(base.max(root.radius_mm))
}

/// Where the trunk under the root comes to rest, in plate coordinates: on the face itself for
/// a small pillar, whose flat end is sunk past it along its own axis.
pub(super) fn trunk_bottom(tree: &SupportTree, profile: &SupportProfile) -> Vec3 {
    let landing = tree.landing();
    if landing.on_model && !landing.on_support && Style::of(tree, profile).small {
        return landing.base;
    }
    Vec3::new(
        landing.base.x,
        landing.base.y,
        profile.pillar_bottom_z(&landing),
    )
}

/// The foot the trunk stands on, as a solid of its own. `None` when the support lands on the
/// model.
pub(super) fn foot(tree: &SupportTree, profile: &SupportProfile, style: Style) -> Option<Tube> {
    let landing = tree.landing();
    if landing.on_model || landing.in_plate {
        return None;
    }
    let trunk_mm = trunk_base_mm(tree, profile, style);
    // The foot stands where the landing found room for it, which is under the trunk unless
    // the model was in the way.
    let centre = landing.pad_centre();
    let top = Vec3::new(centre.x, centre.y, profile.pillar_bottom_z(&landing));
    // A cut foot is drawn with a side to every half sector, so the cut keeps its shape.
    let sides = if landing.pad_cut.is_some() {
        SIDES.max(2 * PAD_SECTORS as u32)
    } else {
        SIDES
    };
    let mut rings = Vec::with_capacity(2);
    push(&mut rings, 0.0, profile.base_radius_mm().max(trunk_mm));
    push(
        &mut rings,
        profile.size.foot_height_mm,
        plate_radius_mm(profile, trunk_mm),
    );
    Some(Tube {
        top,
        direction: -Vec3::Z,
        rings,
        sides: sides as usize,
        apex: None,
        tail: None,
        floor_z: None,
    })
}

/// Radius of the ring the foot meets the plate on, mm: its rim pulled in by the bevel, and never
/// inside the trunk standing in it.
fn plate_radius_mm(profile: &SupportProfile, trunk_mm: f32) -> f32 {
    (profile.base_radius_mm() - foot_bevel_mm(profile)).max(trunk_mm)
}

/// How many steps the fillet between a trunk and its foot is drawn in.
const FLARE_RINGS: u32 = 4;

/// The fillet widening the pillar out into the pad or raft, or `None` on the model or with no
/// room, drawn with the pillar's facets.
pub(super) fn flare(tree: &SupportTree, profile: &SupportProfile, style: Style) -> Option<Tube> {
    let landing = tree.landing();
    let trunk_mm = trunk_base_mm(tree, profile, style);
    // Inside the pad at every depth it reaches, so it never shows through its side.
    let widest_mm = if profile.raft == Raft::None {
        plate_radius_mm(profile, trunk_mm)
    } else {
        f32::INFINITY
    };
    let lower_mm = (FLARE_DIAMETER_MM / 2.0).min(widest_mm).max(trunk_mm);

    let bottom_z = profile.pillar_bottom_z(&landing);
    let root_z = tree.root().position.z;
    // Only the pillar under a head is filleted, never the head itself.
    let head_mm = if tree.root().is_leaf() && !style.small {
        profile.size.head_mm
    } else {
        0.0
    };
    let room_mm = (root_z - bottom_z - head_mm).max(0.0);
    // The trunk narrows going up, so the fillet meets it where it is that much narrower:
    // r(top) + rise = lower with r falling `narrowing` per mm, and never past the room.
    let narrowing = (trunk_mm - super::trunk_radius_at_mm(tree, profile, root_z))
        / (root_z - bottom_z).max(RING_EPSILON_MM);
    let rise_mm = ((lower_mm - trunk_mm) / (1.0 - narrowing).max(RING_EPSILON_MM)).min(room_mm);
    if rise_mm < RING_EPSILON_MM {
        return None;
    }
    let upper_mm = super::trunk_radius_at_mm(tree, profile, bottom_z + rise_mm);

    // A quarter circle, tangent to the pillar at its top and to the pad at its foot, so
    // the joint carries no notch for the peel to start a crack in.
    let mut rings = Vec::with_capacity(FLARE_RINGS as usize + 2);
    for step in 0..=FLARE_RINGS {
        let angle = std::f32::consts::FRAC_PI_2 * step as f32 / FLARE_RINGS as f32;
        push(
            &mut rings,
            rise_mm * angle.sin(),
            rise_mm.mul_add(1.0 - angle.cos(), upper_mm),
        );
    }
    push(
        &mut rings,
        rise_mm + profile.footing_height_mm() * FOOT_BITE,
        upper_mm + rise_mm,
    );

    Some(Tube {
        top: Vec3::new(landing.base.x, landing.base.y, bottom_z + rise_mm),
        direction: -Vec3::Z,
        rings,
        sides: SIDES as usize,
        apex: None,
        tail: None,
        floor_z: None,
    })
}

/// Radius of what a support standing on the plate meets the raft with, mm: the bottom of its
/// flare.
pub(crate) fn footing_radius_mm(tree: &SupportTree, profile: &SupportProfile) -> f32 {
    let trunk_mm = trunk_base_mm(tree, profile, Style::of(tree, profile));
    (FLARE_DIAMETER_MM / 2.0).max(trunk_mm)
}
