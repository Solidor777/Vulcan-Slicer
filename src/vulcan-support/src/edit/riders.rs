// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Supports that stand on other supports, and which of them have nothing left under them.

use glam::Vec3;

use crate::profile::{Profiles, SupportProfile};
use crate::tree::SupportTree;

/// How far off an axis a landing may lie and still be on it, mm: growth puts it on the axis, and
/// moving a set moves it by float error alone.
const SEAT_MM: f32 = 1e-2;

/// The trees of `trees` standing on a support that does not reach the plate or the model: what
/// was under them is gone or moved, or itself stands on such a one.
pub(super) fn lost(trees: &[SupportTree], profiles: Profiles<'_>) -> Vec<usize> {
    let mut grounded: Vec<bool> = trees
        .iter()
        .map(|tree| !tree.landing().on_support)
        .collect();
    loop {
        let found: Vec<usize> = (0..trees.len())
            .filter(|&rider| !grounded[rider])
            .filter(|&rider| {
                let at = trees[rider].landing().base;
                trees.iter().enumerate().any(|(host, tree)| {
                    grounded[host] && seats(tree, profiles.of(tree.group()), at)
                })
            })
            .collect();
        if found.is_empty() {
            break;
        }
        for rider in found {
            grounded[rider] = true;
        }
    }
    (0..trees.len()).filter(|&tree| !grounded[tree]).collect()
}

/// Whether `at` lies on an axis of `host` another support may stand on, as growth offers them:
/// every strut not under a tip, and the trunk down to its foot.
fn seats(host: &SupportTree, profile: &SupportProfile, at: Vec3) -> bool {
    let nodes = host.nodes();
    let struts = host
        .struts()
        .filter(|(child, _)| !nodes[*child].is_leaf())
        .map(|(child, parent)| (nodes[child].position, nodes[parent].position));
    let (root, landing) = (host.root(), host.landing());
    let foot = landing.base.with_z(profile.pillar_bottom_z(&landing));
    let trunk = (!root.is_leaf()).then_some((root.position, foot));
    struts.chain(trunk).any(|(top, bottom)| {
        let along = bottom - top;
        let share =
            ((at - top).dot(along) / along.length_squared().max(f32::EPSILON)).clamp(0.0, 1.0);
        at.distance(top + along * share) <= SEAT_MM
    })
}
