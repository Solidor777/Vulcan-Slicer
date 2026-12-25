// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! A foot carried to another place on the plate.

use glam::Vec2;

use super::give_way::fits;
use super::joint::{LEAN_SLACK_MM, knee, lean_per_drop, stand_over};
use super::{Refused, put, sizes, tree_index};
use crate::column::{MIN_PILLAR_HEIGHT_MM, landing};
use crate::placed::Placed;
use crate::profile::Profiles;
use crate::set::SupportSet;

/// Puts the foot of the support of `tip` at `to`, the trunk upright over it on a knee the rest of
/// the support leans down to.
pub fn move_foot(
    set: &mut SupportSet,
    tip: usize,
    to: Vec2,
    placed: &Placed<'_>,
) -> Result<(), Refused> {
    let index = tree_index(set, tip);
    let sizes = sizes(set);
    let profiles = Profiles::new(&sizes).ok_or(Refused::NoRoom)?;
    let tree = &set.trees[index];
    let profile = profiles.of(tree.group());
    let lean = lean_per_drop(profile);
    let top = tree.nodes()[knee(tree).unwrap_or(tree.root_index())].position;
    let across = top.truncate().distance(to);
    let lowest = profile.footing_height_mm() + MIN_PILLAR_HEIGHT_MM;
    if top.z < lowest {
        return Err(Refused::BelowTheTip);
    }
    if top.z - across / lean < lowest {
        return Err(Refused::TooSteep);
    }
    let mut moved = tree.clone();
    if across > LEAN_SLACK_MM || knee(tree).is_some() {
        stand_over(&mut moved, to, lean);
    }
    let root = moved.root();
    let stood = landing(
        placed,
        root.position,
        root.radius_mm,
        moved.tip_count(),
        profile,
    )
    .map_err(|_| Refused::NoRoom)?;
    moved.stand_on(stood);
    fits(tree, &moved, placed, profiles)?;
    put(set, index, moved, profiles)
}
