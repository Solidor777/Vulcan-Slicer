// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Whether a moved support may stand, and the joints shifted to let it.

use glam::Vec3;

use super::Refused;
use super::joint::{LEAN_SLACK_MM, lean_per_drop};
use crate::clear::{Beam, clear, turns};
use crate::column::MIN_PILLAR_HEIGHT_MM;
use crate::mesher::{LEAST_AIR_MM, sound};
use crate::placed::Placed;
use crate::profile::{Profiles, SupportProfile};
use crate::tree::SupportTree;

/// The most joints one move may shift to make room.
const MOST_JOINTS: usize = 4;
/// The furthest a joint is shifted to make room, mm: further is a different support.
const MOST_GIVE_MM: f32 = 5.0;
/// The ring radii tried around a joint, mm, nearest first.
const RINGS_MM: [f32; 6] = [0.5, 1.0, 2.0, 3.0, 4.0, 5.0];
/// How many directions each ring tries.
const RING_DIRECTIONS: usize = 8;

/// Whether `now`, moved from `was`, may stand: what moved leans no further than it may and keeps
/// off the model, and no body of the support runs into it.
pub(super) fn fits(
    was: &SupportTree,
    now: &SupportTree,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
) -> Result<(), Refused> {
    let profile = profiles.of(now.group());
    for (child, parent) in now.struts() {
        if moved(was, now, child) || moved(was, now, parent) {
            strut_fit(now, child, parent, placed, profile)?;
        }
    }
    sound(now, profiles, placed)
        .then_some(())
        .ok_or(Refused::NoRoom)
}

/// `after`, moved from `before`, its joints beside what moved shifted where that lets it stand;
/// else why it may not.
pub(super) fn eased(
    before: &SupportTree,
    after: &SupportTree,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
) -> Result<SupportTree, Refused> {
    let Err(refused) = fits(before, after, placed, profiles) else {
        return Ok(after.clone());
    };
    let profile = profiles.of(after.group());
    let mut joints = Vec::new();
    for (child, parent) in after.struts() {
        if moved(before, after, child) == moved(before, after, parent)
            || strut_fit(after, child, parent, placed, profile).is_ok()
        {
            continue;
        }
        let free = if moved(before, after, child) {
            parent
        } else {
            child
        };
        if !may_give(after, free) {
            return Err(refused);
        }
        if !joints.contains(&free) {
            joints.push(free);
        }
    }
    if joints.is_empty() || joints.len() > MOST_JOINTS {
        return Err(refused);
    }
    let mut eased = after.clone();
    for joint in joints {
        give_way(&mut eased, joint, placed, profile).ok_or(refused)?;
    }
    fits(before, &eased, placed, profiles).map(|()| eased)
}

/// Whether node `node` of `now` is new or stands elsewhere than in `was`.
fn moved(was: &SupportTree, now: &SupportTree, node: usize) -> bool {
    let at = |tree: &SupportTree| tree.nodes().get(node).map(|node| node.position);
    at(was) != at(now)
}

/// Whether the strut from `child` down to `parent` keeps off the model and, unless it is a head,
/// leans no further than it may. A hand is held to no more air than [`LEAST_AIR_MM`], where
/// growth, with every other place to choose from, keeps the whole distance.
fn strut_fit(
    tree: &SupportTree,
    child: usize,
    parent: usize,
    placed: &Placed<'_>,
    profile: &SupportProfile,
) -> Result<(), Refused> {
    let nodes = tree.nodes();
    let (top, bottom) = (nodes[child], nodes[parent]);
    // The head is meant to touch the model, and its own shape is tested as it is drawn.
    if top.is_leaf() {
        return Ok(());
    }
    let run = top.position - bottom.position;
    if run.truncate().length() > run.z * lean_per_drop(profile) + LEAN_SLACK_MM {
        return Err(Refused::TooSteep);
    }
    let beam = Beam {
        from: top.position,
        to: bottom.position,
        from_radius_mm: top.radius_mm,
        to_radius_mm: bottom.radius_mm,
    }
    .with_clearance(profile.size.distance_mm.min(LEAST_AIR_MM));
    clear(placed, &beam).then_some(()).ok_or(Refused::NoRoom)
}

/// Whether `node` of `tree` may be shifted to make room: a joint no head hangs from, the root
/// only where no head run into the plate ends there.
fn may_give(tree: &SupportTree, node: usize) -> bool {
    let nodes = tree.nodes();
    let is_neck = nodes
        .iter()
        .any(|above| above.parent == Some(node) && above.is_leaf());
    !nodes[node].is_leaf() && !is_neck && (node != tree.root_index() || !tree.landing().in_plate)
}

/// Moves joint `joint` of `tree` to the nearest place within [`MOST_GIVE_MM`] where every strut
/// at it fits; the root only down, so the foot stays where it is.
fn give_way(
    tree: &mut SupportTree,
    joint: usize,
    placed: &Placed<'_>,
    profile: &SupportProfile,
) -> Option<()> {
    let from = tree.nodes()[joint].position;
    let level: Vec<Vec3> = if joint == tree.root_index() {
        Vec::new()
    } else {
        RINGS_MM
            .iter()
            .flat_map(|radius_mm| {
                turns(RING_DIRECTIONS).map(move |way| (way * *radius_mm).extend(0.0))
            })
            .collect()
    };
    // A joint lowered leans every branch above it less.
    let drops = RINGS_MM.map(|drop_mm| Vec3::Z * -drop_mm);
    let lowered = level.iter().map(|shift| *shift - Vec3::Z * shift.length());
    let mut shifts: Vec<Vec3> = level.iter().copied().chain(drops).chain(lowered).collect();
    shifts.retain(|shift| shift.length() <= MOST_GIVE_MM);
    shifts.sort_by(|a, b| a.length().total_cmp(&b.length()));
    let to = shifts.into_iter().map(|shift| from + shift).find(|to| {
        let mut trial = tree.clone();
        trial.move_node(joint, *to);
        holds(&trial, joint, placed, profile)
    })?;
    tree.move_node(joint, to);
    Some(())
}

/// Whether every strut meeting joint `joint` fits and still runs down from child to parent, and a
/// root stays no lower than the shortest pillar over its foot.
fn holds(tree: &SupportTree, joint: usize, placed: &Placed<'_>, profile: &SupportProfile) -> bool {
    let nodes = tree.nodes();
    let meeting = tree
        .struts()
        .filter(|(child, parent)| *child == joint || *parent == joint)
        .all(|(child, parent)| {
            nodes[child].position.z > nodes[parent].position.z
                && strut_fit(tree, child, parent, placed, profile).is_ok()
        });
    let lowest = profile.pillar_bottom_z(&tree.landing()) + MIN_PILLAR_HEIGHT_MM;
    meeting && (joint != tree.root_index() || nodes[joint].position.z >= lowest)
}
