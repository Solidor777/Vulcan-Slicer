// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! A tip of a small pillar carried to another place: the strut runs from the new contact to the
//! foot where it stood.

use glam::Vec3;

use super::Refused;
use super::joint::{LEAN_SLACK_MM, lean_per_drop};
use crate::column::MIN_PILLAR_HEIGHT_MM;
use crate::mesher::{is_small, sound};
use crate::placed::Placed;
use crate::profile::Profiles;
use crate::tree::{SupportTree, TreeNode};

/// The small pillar `tree` with its tip at `contact`.
pub(super) fn tip_moved(
    tree: &SupportTree,
    contact: Vec3,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
) -> Result<SupportTree, Refused> {
    let profile = profiles.of(tree.group());
    let landing = tree.landing();
    let run = contact - landing.base;
    if run.z < MIN_PILLAR_HEIGHT_MM {
        return Err(Refused::BelowTheTip);
    }
    if run.truncate().length() > run.z * lean_per_drop(profile) + LEAN_SLACK_MM {
        return Err(Refused::TooSteep);
    }
    let tip = tree.nodes().iter().find(|node| node.is_leaf());
    let tip = TreeNode {
        position: contact,
        parent: None,
        ..*tip.ok_or(Refused::NoRoom)?
    };
    let mut moved = SupportTree::new(vec![tip], 0, landing);
    moved.settle(tree.group());
    // Longer than a thin strut may run, it is no small pillar.
    if !is_small(&moved, profile) || !sound(&moved, profiles, placed) {
        return Err(Refused::NoRoom);
    }
    Ok(moved)
}
