// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Joints moved so that no strut leans further than it may.

use glam::Vec2;

use super::Refused;
use crate::column::{MAX_LEAN_PER_DROP, MIN_PILLAR_HEIGHT_MM};
use crate::profile::SupportProfile;
use crate::tree::SupportTree;

/// How far past its lean a strut may run, and how near a point is taken as straight over
/// another, mm: float noise at plate scale.
pub(super) const LEAN_SLACK_MM: f32 = 1e-3;

/// The ground a strut may cover per mm it descends: the type's steepest lean, never past 45
/// degrees.
pub(super) fn lean_per_drop(profile: &SupportProfile) -> f32 {
    profile
        .size
        .steepest_lean_deg
        .to_radians()
        .tan()
        .min(MAX_LEAN_PER_DROP)
}

/// `tree`, its tip at node `leaf` moved, on the foot it stood on: the joints under the tip lowered
/// as far as their branches need, and a knee over a foot the trunk is no longer over.
pub(super) fn foot_kept(
    tree: &SupportTree,
    leaf: usize,
    profile: &SupportProfile,
) -> Result<SupportTree, Refused> {
    let landing = tree.landing();
    // A head run into the plate has no foot to keep.
    if landing.in_plate {
        return Err(Refused::BelowTheTip);
    }
    let lean = lean_per_drop(profile);
    let lowest = profile.pillar_bottom_z(&landing) + MIN_PILLAR_HEIGHT_MM;
    let neck = tree.nodes()[leaf].parent.unwrap_or(leaf);
    if !landing.on_support && tree.nodes()[neck].position.z < lowest {
        return Err(Refused::BelowTheTip);
    }
    let mut kept = tree.clone();
    let mut under = kept.nodes()[neck].parent;
    while let Some(joint) = under {
        let at = kept.nodes()[joint].position;
        let highest = kept
            .nodes()
            .iter()
            .filter(|above| above.parent == Some(joint) && !above.is_leaf())
            .map(|above| {
                let across = above.position.truncate().distance(at.truncate());
                above.position.z - across / lean
            })
            .fold(at.z, f32::min);
        kept.move_node(joint, at.truncate().extend(highest));
        under = kept.nodes()[joint].parent;
    }
    let root = kept.root().position;
    let across = root.truncate().distance(landing.base.truncate());
    if landing.on_support {
        if across > (root.z - landing.base.z) * lean + LEAN_SLACK_MM {
            return Err(Refused::TooSteep);
        }
        return Ok(kept);
    }
    if across > LEAN_SLACK_MM {
        stand_over(&mut kept, landing.base.truncate(), lean);
    }
    if kept.root().position.z < lowest {
        return Err(Refused::TooSteep);
    }
    Ok(kept)
}

/// The knee of `tree`: a root that only bends the one strut above it.
pub(super) fn knee(tree: &SupportTree) -> Option<usize> {
    let root = tree.root_index();
    let nodes = tree.nodes();
    let mut above = (0..nodes.len()).filter(|node| nodes[*node].parent == Some(root));
    let only = above.next().filter(|_| above.next().is_none());
    only.filter(|node| !nodes[*node].is_leaf())
}

/// Puts the root of `tree` over `at`, on a knee that what was the root leans down to by `lean`.
pub(super) fn stand_over(tree: &mut SupportTree, at: Vec2, lean: f32) {
    let knee = knee(tree);
    let top = tree.nodes()[knee.unwrap_or(tree.root_index())].position;
    let across = top.truncate().distance(at);
    if knee.is_none() {
        let radius_mm = tree.root().radius_mm;
        tree.stand_on_knee(tree.root().position, radius_mm);
    }
    tree.move_node(tree.root_index(), at.extend(top.z - across / lean));
}
