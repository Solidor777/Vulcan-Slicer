// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! A tip put on the model by hand, and one carried to another place.

use vulcan_geom::Spot;
use vulcan_task::{Cancelled, TaskContext};

use super::{
    Refused, contact_of, footing, give_way, group_of, joint, pillar, put, renamed, sizes, spot_at,
    tree_index,
};
use crate::branch::grow;
use crate::column::{NoHead, SupportPoint, has_head, head_of};
use crate::groups::Group;
use crate::mesher::is_small;
use crate::placed::{ModelParts, Placed};
use crate::profile::{Profiles, SupportProfile};
use crate::set::{Maker, NoStand, SupportSet, Tip};
use crate::tree::SupportTree;

/// Puts a tip at `spot` with a support of `group` under it, which may run into a thicker one that
/// stands already, and answers the new tip.
pub fn add(
    set: &mut SupportSet,
    spot: Spot,
    group: Group,
    maker: Maker,
    model: &ModelParts,
    placed: &Placed<'_>,
    task: &TaskContext,
) -> Result<Result<usize, Refused>, Cancelled> {
    let contact = match contact_of(model, placed, spot) {
        Ok(contact) => contact,
        Err(why) => return Ok(Err(why)),
    };
    let mut sizes = sizes(set);
    let number = set.groups.iter().position(|each| *each == group);
    let number = number.unwrap_or(sizes.len());
    if number == sizes.len() {
        sizes.push(SupportProfile::of(&group, &set.base));
    }
    let Some(profiles) = Profiles::new(&sizes) else {
        return Ok(Err(Refused::NoRoom));
    };
    let point = SupportPoint {
        contact,
        group: number as u16,
    };
    let grown = grow(&[point], &set.trees, placed, profiles, task)?;
    let Some(tree) = grown.trees.first() else {
        let why = match grown.failed.first() {
            Some((_, NoStand::NoSurface)) => Refused::NoSurface,
            _ => Refused::NoRoom,
        };
        return Ok(Err(why));
    };
    let tip = set.tips.len();
    let tree = renamed(tree, &[tip]);
    // The tree names its group by number, which the set now has to have.
    group_of(set, group);
    let stands = tree.contacts().next().unwrap_or(contact);
    set.tips.push(Tip {
        spot: spot_at(model, placed, stands, spot.facing, spot.origin),
        maker,
        island: false,
    });
    set.trees.push(tree);
    Ok(Ok(tip))
}

/// Carries the tip `tip` to `to`, its head with it, the foot of its support left where it stands
/// while the struts can still reach it.
pub fn move_tip(
    set: &mut SupportSet,
    tip: usize,
    to: Spot,
    model: &ModelParts,
    placed: &Placed<'_>,
) -> Result<(), Refused> {
    let contact = contact_of(model, placed, to)?;
    let index = tree_index(set, tip);
    let sizes = sizes(set);
    let profiles = Profiles::new(&sizes).ok_or(Refused::NoRoom)?;
    let tree = &set.trees[index];
    let leaf = tree
        .nodes()
        .iter()
        .position(|node| node.point == Some(tip))
        .ok_or(Refused::NoRoom)?;
    let profile = profiles.of(tree.group());
    let moved = if is_small(tree, profile) {
        pillar::tip_moved(tree, contact, placed, profiles)?
    } else {
        let head = profiles.of(tree.head_group(leaf));
        let neck = head_of(placed, contact, head).map_err(|why| match why {
            NoHead::Blocked => Refused::NoRoom,
            NoHead::FacesUp => Refused::TooSteep,
        })?;
        let headed = head_put(tree, leaf, contact, neck)?;
        joint::foot_kept(&headed, leaf, profile)
            .and_then(|kept| give_way::eased(tree, &kept, placed, profiles))
            .or_else(|why| {
                let under = footing::stood_under(&headed, leaf, placed, profile).ok_or(why)?;
                give_way::eased(tree, &under, placed, profiles)
            })?
    };
    put(set, index, moved, profiles)?;
    set.tips[tip].spot = spot_at(model, placed, contact, to.facing, to.origin);
    Ok(())
}

/// `tree` with the tip at node `leaf` at `contact` and its head ending at `neck`.
fn head_put(
    tree: &SupportTree,
    leaf: usize,
    contact: glam::Vec3,
    neck: glam::Vec3,
) -> Result<SupportTree, Refused> {
    let node = tree.nodes()[leaf];
    let mut moved = tree.clone();
    moved.move_node(leaf, contact);
    let Some(parent) = node.parent else {
        return Ok(moved);
    };
    // A head with no room under it would run through the model.
    if !has_head(contact, neck) {
        return Err(Refused::NoRoom);
    }
    let shared = tree
        .nodes()
        .iter()
        .enumerate()
        .any(|(index, other)| other.parent == Some(parent) && index != leaf);
    if shared {
        // A neck other branches hang from is their joint: the tip takes a neck of its own.
        moved.bend_under(leaf, neck, node.radius_mm);
    } else {
        moved.move_node(parent, neck);
    }
    Ok(moved)
}
