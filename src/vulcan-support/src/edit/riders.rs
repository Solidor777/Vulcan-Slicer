// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Supports that stand on other supports, and which of them have nothing left under them.

use std::collections::BTreeSet;

use crate::branch::carriers::Carriers;
use crate::profile::{JOIN_DISTANCE_MM, Profiles};
use crate::tree::SupportTree;

/// The trees of `trees` that another stands on.
pub(super) fn carrying(trees: &[SupportTree], profiles: Profiles<'_>) -> BTreeSet<usize> {
    let mut carriers = Carriers::new(JOIN_DISTANCE_MM);
    carriers.take(trees, profiles);
    let riders = trees.iter().enumerate();
    riders
        .filter(|(_, tree)| tree.landing().on_support)
        .flat_map(|(rider, tree)| {
            let hosts = carriers.hosts_of(tree);
            hosts.filter(move |&host| host != rider)
        })
        .collect()
}

/// The trees of `trees` standing on a support that does not reach the plate or the model: what
/// was under them is gone or moved, or itself stands on such a one.
pub(super) fn lost(trees: &[SupportTree], profiles: Profiles<'_>) -> Vec<usize> {
    let mut carriers = Carriers::new(JOIN_DISTANCE_MM);
    // One entry for each tree, in their order.
    carriers.take(trees, profiles);
    let mut grounded: Vec<bool> = trees
        .iter()
        .map(|tree| !tree.landing().on_support)
        .collect();
    loop {
        let found: Vec<usize> = (0..trees.len())
            .filter(|&rider| !grounded[rider])
            .filter(|&rider| {
                let mut hosts = carriers.hosts_of(&trees[rider]);
                hosts.any(|host| host != rider && grounded[host])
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
