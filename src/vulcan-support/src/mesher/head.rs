// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The head of a tip: a flat disc sunk into the model, a pin that keeps a leaning head off the
//! face, and the cone that widens to the strut.

use glam::Vec3;

use super::Style;
use super::tube::{Ring, dome, push};
use crate::column::{SURFACE_EPSILON_MM, pin_mm};
use crate::placed::Placed;
use crate::profile::SupportProfile;
use crate::tree::{Landing, TreeNode};

/// The rings a tube along `direction` starts with: the tip and widening head at a contact, else
/// the joint's width; the head no longer than `length`, so it does not run through the foot.
pub(super) fn head(
    rings: &mut Vec<Ring>,
    node: &TreeNode,
    direction: Vec3,
    profile: &SupportProfile,
    style: Style,
    length: f32,
) {
    let body_mm = style.body_radius_mm(node.radius_mm);
    if !node.is_leaf() {
        dome(rings, body_mm);
        return;
    }
    let depth_mm = style.bite_mm(profile);
    // A small pillar is one width throughout.
    if style.small {
        push(rings, -depth_mm, body_mm);
        return;
    }
    let contact_mm = profile.contact_radius_mm();
    push(rings, -depth_mm, contact_mm);
    if let Some(face) = style.face {
        push(rings, pin_mm(contact_mm, direction, face), contact_mm);
    }
    push(rings, profile.size.head_mm.min(length), body_mm);
}

/// The outward normal of the face of the model `landing` stands on, if it stands on the model
/// itself.
pub(crate) fn ground_normal(placed: &Placed<'_>, landing: Landing) -> Option<Vec3> {
    if !landing.on_model || landing.on_support {
        return None;
    }
    placed
        .raycast(landing.base + Vec3::Z * SURFACE_EPSILON_MM, -Vec3::Z)
        .filter(|hit| hit.distance <= 2.0 * SURFACE_EPSILON_MM)
        .map(|hit| hit.normal)
}

/// The middle of the end a tube along `direction` starts with: of the flat tip, sunk into the
/// model back up the axis, or the pole of the dome at a joint.
pub(super) fn apex_of(
    node: &TreeNode,
    direction: Vec3,
    profile: &SupportProfile,
    style: Style,
) -> Vec3 {
    let depth_mm = if node.is_leaf() {
        style.bite_mm(profile)
    } else {
        style.body_radius_mm(node.radius_mm)
    };
    node.position - direction * depth_mm
}
