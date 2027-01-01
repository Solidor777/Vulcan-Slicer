// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Changes by hand to the supports of a body: a tip added, removed or moved, a foot moved, a type
//! set and a brace put.
//!
//! The solvers are Encrust's, chosen because they keep what a hand did not take hold of where it
//! stands. Every change is made in the coordinates of the description, and one that is refused
//! leaves the set as it was.

use std::collections::BTreeSet;
use std::f64::consts::FRAC_1_SQRT_2;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Spot;
use vulcan_geom::anchor::{FACING_DEG, REACH_MM};
use vulcan_task::{Cancelled, TaskContext};

use crate::base::{hand_pattern, strut_clear, tie};
use crate::branch::grow;
use crate::column::{LAST_RESORT_SLOPE_DEG, SupportPoint, landing_within};
use crate::groups::{Group, SupportType};
use crate::mesher::sound;
use crate::placed::{ModelParts, Placed};
use crate::profile::{Profiles, SupportProfile};
use crate::set::{HandBrace, Maker, SupportSet, Unreached};
use crate::tree::{SupportTree, TreeNode};

mod column;
mod fin;
mod footing;
mod give_way;
mod joint;
mod pillar;
mod riders;
mod tip;

pub use column::move_foot;
pub use fin::{add_fin, find_fin, follow_fin, is_ring, move_fin, remove_fins, set_fin_type};
pub use tip::{add, move_tip};

/// Why a change by hand is not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The model has no surface at the spot.
    NoSurface,
    /// The support would run into the model or find nothing to stand on; for a brace, the model is
    /// in its way or both tips are on one support.
    NoRoom,
    /// Another support stands on the one that is changed and would be left in the air.
    Carries,
    /// A strut or a head would lean further than it may.
    TooSteep,
    /// Too little height is left under the tip for what has to fit there.
    BelowTheTip,
    /// The two ends of a fin are too near each other.
    TooShort,
    /// The fin runs in a ring, which has no two ends to draw it between.
    Ring,
}

/// The tip nearest to `spot` within 0.5 mm on the plate whose own spot faces within 30 degrees of
/// it, on the surface with the same number, and how far off it is, mm. `frame` takes imported coordinates to millimetres on the plate.
pub fn find_tip(set: &SupportSet, spot: Spot, frame: &DAffine3) -> Option<(usize, f64)> {
    set.tips
        .iter()
        .enumerate()
        .filter_map(|(index, tip)| Some((index, apart_mm(tip.spot, spot, frame)?)))
        .filter(|(_, off_mm)| *off_mm <= REACH_MM)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Whether `spot` names the support whose tip is at `held`, as [`find_tip`] reads it.
pub fn names(spot: Spot, held: Spot, frame: &DAffine3) -> bool {
    apart_mm(held, spot, frame).is_some_and(|off_mm| off_mm <= REACH_MM)
}

/// The tip that an edit kept in a list changes, and how far off `spot` it is, mm.
///
/// It is the one [`find_tip`] gives. The rules choose their spots anew on each run, so where there
/// is none it is the nearest tip a rule made on the surface with the same number that faces within
/// 30 degrees and is no further than half the diagonal of the square its group's spacing makes: on
/// a grid of supports every place lies that near to one. `chosen` holds the spots that earlier
/// edits of the list chose for a tip, by adding or moving it. A tip at one of them, or made by
/// hand, is never taken so, and a `spot` that names one of them is looked for only where it stands.
pub fn follow_tip(
    set: &SupportSet,
    spot: Spot,
    chosen: &[Spot],
    frame: &DAffine3,
) -> Option<(usize, f64)> {
    let is_chosen = |spot: Spot| chosen.iter().any(|&held| names(spot, held, frame));
    find_tip(set, spot, frame).or_else(|| {
        if is_chosen(spot) {
            return None;
        }
        set.tips
            .iter()
            .enumerate()
            .filter(|(_, tip)| matches!(tip.maker, Maker::Rule { .. }) && !is_chosen(tip.spot))
            .filter_map(|(index, tip)| Some((index, apart_mm(tip.spot, spot, frame)?)))
            .filter(|&(index, off_mm)| off_mm <= follow_reach_mm(set, index))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    })
}

/// How far apart on the plate the spot of a tip and `spot` are, mm; `None` where the two have
/// different numbers or face more than 30 degrees apart.
fn apart_mm(tip: Spot, spot: Spot, frame: &DAffine3) -> Option<f64> {
    let least_cos = FACING_DEG.to_radians().cos();
    (tip.origin == spot.origin && tip.facing.dot(spot.facing) >= least_cos)
        .then(|| frame.transform_vector3(tip.at - spot.at).length())
}

/// How far from a spot the rule's tip `tip` may be and still be followed to, mm.
fn follow_reach_mm(set: &SupportSet, tip: usize) -> f64 {
    let tree = &set.trees[tree_index(set, tip)];
    let node = tree.nodes().iter().position(|node| node.point == Some(tip));
    let group = tree.head_group(node.expect("a tree has a node for each of its tips"));
    f64::from(set.groups[usize::from(group)].spacing_mm) * FRAC_1_SQRT_2
}

/// The trees of `set` that another support stands on, as indices into its trees.
pub(crate) fn carrying(set: &SupportSet) -> BTreeSet<usize> {
    let sizes = sizes(set);
    let Some(profiles) = Profiles::new(&sizes) else {
        return BTreeSet::new();
    };
    riders::carrying(&set.trees, profiles)
}

/// Removes `tips`, and each trunk with its last tip. A support that stood on one that is gone is
/// grown again alone; the tips of one that finds no stand are removed too and come back in the
/// list.
pub fn remove(
    set: &mut SupportSet,
    tips: &[usize],
    placed: &Placed<'_>,
    task: &TaskContext,
) -> Result<Vec<Unreached>, Cancelled> {
    let sizes = sizes(set);
    let Some(profiles) = Profiles::new(&sizes) else {
        return Ok(Vec::new());
    };
    let kept: Vec<SupportTree> = set
        .trees
        .iter()
        .filter_map(|tree| {
            let cut: Vec<usize> = (0..tree.nodes().len())
                .filter(|node| {
                    tree.nodes()[*node]
                        .point
                        .is_some_and(|tip| tips.contains(&tip))
                })
                .collect();
            tree.without(&cut)
        })
        .collect();
    let lost = riders::lost(&kept, profiles);
    let mut trees = Vec::with_capacity(kept.len());
    let mut unreached = Vec::new();
    for (index, tree) in kept.into_iter().enumerate() {
        task.check()?;
        if !lost.contains(&index) {
            trees.push(tree);
            continue;
        }
        let (named, points): (Vec<usize>, Vec<SupportPoint>) = tree
            .nodes()
            .iter()
            .enumerate()
            .filter_map(|(node, at)| {
                let point = SupportPoint {
                    contact: at.position,
                    group: tree.head_group(node),
                };
                Some((at.point?, point))
            })
            .unzip();
        let grown = grow(&points, &[], placed, profiles, task)?;
        trees.extend(grown.trees.iter().map(|tree| renamed(tree, &named)));
        unreached.extend(grown.failed.iter().map(|&(point, why)| Unreached {
            spot: set.tips[named[point]].spot,
            why,
        }));
    }
    set.trees = trees;
    set.drop_unused();
    Ok(unreached)
}

/// Builds the supports of `tips` to `size`: a tree all of whose tips are named is built to it
/// whole, else only the heads of those named. Answers the tips left as they were, each with why.
pub fn set_type(
    set: &mut SupportSet,
    tips: &[usize],
    size: &SupportType,
    placed: &Placed<'_>,
) -> Vec<(usize, Refused)> {
    let mut refused = Vec::new();
    for index in 0..set.trees.len() {
        let tree = &set.trees[index];
        let named: Vec<usize> = tree.points().filter(|tip| tips.contains(tip)).collect();
        if named.is_empty() {
            continue;
        }
        let whole = named.len() == tree.tip_count();
        let group = group_of(
            set,
            Group {
                size: size.clone(),
                ..set.groups[usize::from(set.trees[index].group())].clone()
            },
        );
        let sizes = sizes(set);
        let Some(profiles) = Profiles::new(&sizes) else {
            continue;
        };
        let tree = &set.trees[index];
        let built = if whole {
            built_whole(tree, group, placed, profiles)
        } else {
            Some(built_heads(tree, &named, group, profiles))
        };
        let stands = built.filter(|built| sound(built, profiles, placed));
        let done = match stands {
            Some(built) => put(set, index, built, profiles),
            None => Err(Refused::NoRoom),
        };
        if let Err(why) = done {
            refused.extend(named.into_iter().map(|tip| (tip, why)));
        }
    }
    set.drop_unused();
    refused.sort_unstable_by_key(|(tip, _)| *tip);
    refused
}

/// Ties the trunks of the tips `first` and `second`, in the set's brace pattern.
pub fn brace(
    set: &mut SupportSet,
    first: usize,
    second: usize,
    placed: &Placed<'_>,
) -> Result<(), Refused> {
    let (one, two) = (tree_index(set, first), tree_index(set, second));
    if one == two {
        return Err(Refused::NoRoom);
    }
    let pair = |hand: &HandBrace| {
        let tied = (set.tree_of(hand.first), set.tree_of(hand.second));
        tied == (Some(one), Some(two)) || tied == (Some(two), Some(one))
    };
    if set.braces.iter().any(pair) {
        return Ok(());
    }
    let sizes = sizes(set);
    let profiles = Profiles::new(&sizes).ok_or(Refused::NoRoom)?;
    let (from_mm, cross) = hand_pattern(set.base.braces);
    let (low, high) = (one.min(two), one.max(two));
    let trunks = [&set.trees[low], &set.trees[high]];
    let struts = tie(trunks[0], trunks[1], profiles, from_mm, cross);
    if struts.is_empty() {
        return Err(Refused::BelowTheTip);
    }
    if !struts
        .iter()
        .any(|strut| strut_clear(placed, trunks, profiles, strut))
    {
        return Err(Refused::NoRoom);
    }
    set.braces.push(HandBrace { first, second });
    Ok(())
}

/// What each group of `set` is built to.
pub(crate) fn sizes(set: &SupportSet) -> Vec<SupportProfile> {
    set.groups
        .iter()
        .map(|group| SupportProfile::of(group, &set.base))
        .collect()
}

/// The number of `group` in `set`, which gets it where it has none like it.
pub(crate) fn group_of(set: &mut SupportSet, group: Group) -> u16 {
    let found = set.groups.iter().position(|each| *each == group);
    let index = found.unwrap_or_else(|| {
        set.groups.push(group);
        set.groups.len() - 1
    });
    index as u16
}

/// The index of the tree that carries `tip`, which every tip of a set has.
fn tree_index(set: &SupportSet, tip: usize) -> usize {
    set.tree_of(tip).expect("every tip is on a tree")
}

/// Puts `tree` in place of tree `index`, unless a support that stands on another would be left
/// in the air.
fn put(
    set: &mut SupportSet,
    index: usize,
    tree: SupportTree,
    profiles: Profiles<'_>,
) -> Result<(), Refused> {
    let before = riders::lost(&set.trees, profiles);
    let was = std::mem::replace(&mut set.trees[index], tree);
    let left = riders::lost(&set.trees, profiles);
    if left.iter().any(|rider| !before.contains(rider)) {
        set.trees[index] = was;
        return Err(Refused::Carries);
    }
    Ok(())
}

/// The spot at `contact` (description) on the surface numbered `origin`, facing as that surface
/// does there where it faces nearly as `facing`, else as `facing`; in imported coordinates.
pub(crate) fn spot_at(
    model: &ModelParts,
    placed: &Placed<'_>,
    contact: Vec3,
    facing: DVec3,
    origin: u32,
) -> Spot {
    let wanted = facing_out(model, facing);
    let normal = placed
        .surface_at(contact, Some(wanted), REACH_MM as f32, Some(origin))
        .map_or(wanted.as_dvec3(), |hit| hit.normal);
    Spot {
        at: model.frame.inverse().transform_point3(contact.as_dvec3()),
        facing: (model.frame.matrix3.transpose() * normal).normalize_or_zero(),
        origin,
    }
}

/// The direction `facing` of imported coordinates in those of the description.
fn facing_out(model: &ModelParts, facing: DVec3) -> Vec3 {
    // A normal goes by the inverse transpose, which keeps it square to its face.
    let out = model.frame.matrix3.inverse().transpose() * facing;
    out.normalize_or_zero().as_vec3()
}

/// The point of the surface `spot` names, in the coordinates of the description.
fn contact_of(model: &ModelParts, placed: &Placed<'_>, spot: Spot) -> Result<Vec3, Refused> {
    let near = model.frame.transform_point3(spot.at).as_vec3();
    let facing = facing_out(model, spot.facing);
    placed
        .surface_at(near, Some(facing), REACH_MM as f32, Some(spot.origin))
        .map(|hit| hit.at.as_vec3())
        .ok_or(Refused::NoSurface)
}

/// `tree`, grown from points of its own, with each tip renamed to the one `named` gives for its
/// point.
pub(crate) fn renamed(tree: &SupportTree, named: &[usize]) -> SupportTree {
    let nodes = tree
        .nodes()
        .iter()
        .map(|node| TreeNode {
            point: node.point.map(|point| named[point]),
            ..*node
        })
        .collect();
    let mut renamed = SupportTree::new(nodes, tree.root_index(), tree.landing());
    renamed.settle(tree.group());
    renamed
}

/// `tree` built whole to `group`: each strut as wide as the tips it carries ask, and the foot
/// stood again; `None` where that foot has no room.
fn built_whole(
    tree: &SupportTree,
    group: u16,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
) -> Option<SupportTree> {
    let profile = profiles.of(group);
    let mut nodes = tree.nodes().to_vec();
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    // A node stands above what it hangs from, so the highest are widened first.
    order.sort_by(|a, b| nodes[*b].position.z.total_cmp(&nodes[*a].position.z));
    let mut carried: Vec<Option<f32>> = vec![None; nodes.len()];
    for node in order {
        let radius_mm = carried[node].unwrap_or(profile.pillar_radius_mm());
        nodes[node].radius_mm = radius_mm;
        if let Some(parent) = nodes[node].parent {
            carried[parent] = Some(carried[parent].map_or(radius_mm, |other| {
                profile.merged_radius_mm(other, radius_mm)
            }));
        }
    }
    let mut built = SupportTree::new(nodes, tree.root_index(), tree.landing());
    built.set_group(group);
    let landing = tree.landing();
    if !landing.on_support && !landing.in_plate {
        let root = built.root();
        let stood = landing_within(
            placed,
            root.position,
            root.radius_mm,
            built.tip_count(),
            profile,
            LAST_RESORT_SLOPE_DEG,
        );
        built.stand_on(stood.ok()?);
    }
    Some(built)
}

/// `tree` with the heads of `tips` built to `group`.
fn built_heads(
    tree: &SupportTree,
    tips: &[usize],
    group: u16,
    profiles: Profiles<'_>,
) -> SupportTree {
    let nodes = tree
        .nodes()
        .iter()
        .map(|node| match node.point {
            Some(tip) if tips.contains(&tip) => TreeNode {
                radius_mm: profiles.of(group).pillar_radius_mm(),
                head: Some(group),
                ..*node
            },
            _ => *node,
        })
        .collect();
    let mut built = SupportTree::new(nodes, tree.root_index(), tree.landing());
    built.settle(tree.group());
    built
}

#[cfg(test)]
mod tests;
