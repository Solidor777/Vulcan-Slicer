// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Which support a ray meets, which tips a grab stands for and which supports are inside a region
//! of the view.
//!
//! Source: Encrust, which takes the support whose drawn width the ray enters first, else the one
//! it passes nearest on screen, and then its part by a wider aim. Chosen because a thin support
//! can be taken without a click being lost to a wider one behind it.

use glam::Vec3;

use crate::edit::sizes;
use crate::mesher::{is_small, trunk_radius_at_mm};
use crate::profile::{Profiles, SupportProfile};
use crate::set::SupportSet;
use crate::tree::SupportTree;

/// Below this a segment is a point, or a ray runs parallel to it.
const PARALLEL_EPSILON: f32 = 1e-9;

/// How much wider than what is drawn a joint or a tip is aimed at. A ball the size of the stick
/// it sits on could never be hit first.
const JOINT_REACH: f32 = 1.6;

/// The least sine of the angle between a ray and a stick its way in is reckoned at: along the
/// stick itself it would begin endlessly far off.
const LEAST_SLANT: f32 = 0.2;

/// How far apart the points of a trunk looked at by [`in_view`] are, mm.
const SAMPLE_MM: f32 = 0.5;

/// Which piece of a support a ray met.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// A tip, by its node in the tree.
    Tip(usize),
    /// A joint or the strut under it, by the node of the tree it hangs under.
    Branch(usize),
    /// The stick under the root, down to the foot.
    Trunk,
    /// Where the trunk stands.
    Foot,
}

/// What a ray met.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grab {
    /// Index of the tree in the set.
    pub tree: usize,
    /// The piece of it.
    pub part: Part,
    /// How far along the ray it was met, mm.
    pub along_mm: f32,
}

/// What the pointer aims at for a part: a capsule `from`..`to` of radius `radius_mm`, drawn
/// `drawn_mm` wide at its two ends.
#[derive(Clone, Copy)]
struct Aim {
    part: Part,
    from: Vec3,
    to: Vec3,
    radius_mm: f32,
    drawn_mm: (f32, f32),
}

/// How a ray passes one part. Misses are in shares of the slack there, so compared as the screen
/// shows them.
struct Met {
    part: Part,
    along_mm: f32,
    /// Where along the ray what is drawn of the part begins, mm.
    enters_mm: f32,
    off_aim: f32,
    off_drawn: f32,
}

/// The part of a support the ray from `from` along `direction` takes. `slack_mm` gives how far
/// the ray may pass a part and still take it, at a distance along the ray. `beyond_mm` gives how
/// far a point lies into what is cut away from the view, above 0 there; it has to change evenly
/// along any line. What is cut away of a support is not met.
pub fn grab(
    set: &SupportSet,
    from: Vec3,
    direction: Vec3,
    slack_mm: impl Fn(f32) -> f32,
    beyond_mm: impl Fn(Vec3) -> f32,
) -> Option<Grab> {
    let sizes = sizes(set);
    let profiles = Profiles::new(&sizes)?;
    let direction = direction.normalize_or_zero();
    set.trees
        .iter()
        .enumerate()
        .filter_map(|(tree, support)| {
            let met: Vec<Met> = aims(support, profiles.of(support.group()))
                .into_iter()
                .filter_map(|aim| shown(aim, &beyond_mm))
                .filter_map(|aim| meet(aim, from, direction, &slack_mm))
                .collect();
            // The support is told by what is drawn of it, its part then by the wider aim.
            let drawn = met
                .iter()
                .map(|met| (met.off_drawn, met.enters_mm))
                .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))?;
            let nearest = met.iter().min_by(|a, b| {
                a.off_aim
                    .total_cmp(&b.off_aim)
                    .then_with(|| a.along_mm.total_cmp(&b.along_mm))
                    .then_with(|| rank(a.part).cmp(&rank(b.part)))
            })?;
            // The stick stands over its own foot and both carry the same tips, so seen from above
            // a ray that meets the foot means the foot.
            let foot = met
                .iter()
                .find(|met| met.part == Part::Foot && met.off_aim == 0.0);
            let part = match foot {
                Some(foot) if nearest.part == Part::Trunk => foot,
                _ => nearest,
            };
            let grab = Grab {
                tree,
                part: part.part,
                along_mm: part.along_mm,
            };
            Some((drawn, grab))
        })
        .min_by(|(a, _), (b, _)| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
        .map(|(_, grab)| grab)
}

/// The tips `grab` stands for: a tip or the branch under one tip, that tip; anything lower, all
/// the tips it carries.
pub fn tips_of(set: &SupportSet, grab: Grab) -> Vec<usize> {
    let tree = &set.trees[grab.tree];
    let under = match grab.part {
        Part::Tip(node) | Part::Branch(node) => node,
        Part::Trunk | Part::Foot => return tree.points().collect(),
    };
    let nodes = tree.nodes();
    let hangs = |mut node: usize| loop {
        if node == under {
            return true;
        }
        match nodes[node].parent {
            Some(parent) => node = parent,
            None => return false,
        }
    };
    (0..nodes.len())
        .filter(|&node| hangs(node))
        .filter_map(|node| nodes[node].point)
        .collect()
}

/// The tips whose contact or whose trunk has a point `inside`, in order.
pub fn in_view(set: &SupportSet, inside: impl Fn(Vec3) -> bool) -> Vec<usize> {
    let mut found = Vec::new();
    for tree in &set.trees {
        let (top, base) = (tree.root().position, tree.landing().base);
        let steps = (top.distance(base) / SAMPLE_MM).ceil().max(1.0) as u32;
        let trunk = (0..=steps).any(|step| inside(top.lerp(base, step as f32 / steps as f32)));
        found.extend(
            tree.nodes()
                .iter()
                .filter(|node| node.is_leaf() && (trunk || inside(node.position)))
                .filter_map(|node| node.point),
        );
    }
    found.sort_unstable();
    found
}

/// Every part of `tree` as the pointer aims at it.
fn aims(tree: &SupportTree, profile: &SupportProfile) -> Vec<Aim> {
    let nodes = tree.nodes();
    let small = is_small(tree, profile);
    let landing = tree.landing();
    let foot_z = profile.pillar_bottom_z(&landing);
    let trunk_mm = trunk_radius_at_mm(tree, profile, foot_z);
    let width = |node: usize| {
        if node == tree.root_index() {
            trunk_radius_at_mm(tree, profile, nodes[node].position.z)
        } else {
            nodes[node].radius_mm
        }
    };
    // A head narrows to its contact; a small pillar is one width throughout.
    let end = |node: usize| {
        if nodes[node].is_leaf() && !small {
            profile.contact_radius_mm().min(width(node))
        } else {
            width(node)
        }
    };
    let ball = |part, at: Vec3, drawn: f32| Aim {
        part,
        from: at,
        to: at,
        radius_mm: drawn * JOINT_REACH,
        drawn_mm: (drawn, drawn),
    };
    let stick = |part, from: Vec3, to: Vec3, drawn: (f32, f32)| Aim {
        part,
        from,
        to,
        radius_mm: drawn.0.max(drawn.1),
        drawn_mm: drawn,
    };

    let mut aims = Vec::with_capacity(2 * nodes.len() + 2);
    for (index, node) in nodes.iter().enumerate() {
        let part = if node.is_leaf() {
            Part::Tip(index)
        } else if index == tree.root_index() {
            Part::Trunk
        } else {
            Part::Branch(index)
        };
        aims.push(ball(part, node.position, end(index)));
    }
    for (child, parent) in tree.struts() {
        let wide = (end(child), width(child));
        let part = Part::Branch(child);
        aims.push(stick(
            part,
            nodes[child].position,
            nodes[parent].position,
            wide,
        ));
    }
    let root = tree.root().position;
    let wide = (end(tree.root_index()), trunk_mm);
    aims.push(stick(Part::Trunk, root, landing.base.with_z(foot_z), wide));
    let pad_mm = if landing.on_model {
        trunk_mm
    } else {
        profile.base_radius_mm().max(trunk_mm)
    };
    aims.push(stick(
        Part::Foot,
        landing.base.with_z(foot_z),
        landing.base,
        (pad_mm, pad_mm),
    ));
    aims
}

/// What the view shows of `aim`; `None` when all of it is cut away.
fn shown(mut aim: Aim, beyond_mm: &impl Fn(Vec3) -> f32) -> Option<Aim> {
    let (from, to) = (beyond_mm(aim.from), beyond_mm(aim.to));
    if from > 0.0 && to > 0.0 {
        return None;
    }
    if from > 0.0 || to > 0.0 {
        let share = from / (from - to);
        let at = aim.from.lerp(aim.to, share);
        let drawn = aim.drawn_mm.0 + (aim.drawn_mm.1 - aim.drawn_mm.0) * share;
        if from > 0.0 {
            (aim.from, aim.drawn_mm.0) = (at, drawn);
        } else {
            (aim.to, aim.drawn_mm.1) = (at, drawn);
        }
    }
    Some(aim)
}

/// How the ray passes `aim`; `None` past the slack.
fn meet(aim: Aim, from: Vec3, direction: Vec3, slack_mm: &impl Fn(f32) -> f32) -> Option<Met> {
    let (along_mm, distance, share) = closest_approach(from, direction, aim.from, aim.to);
    let reach = slack_mm(along_mm).max(0.0);
    let share_of = |off_mm: f32| if reach > 0.0 { off_mm / reach } else { off_mm };
    let miss = (distance - aim.radius_mm).max(0.0);
    let drawn_mm = aim.drawn_mm.0 + (aim.drawn_mm.1 - aim.drawn_mm.0) * share;
    let off_mm = (distance - drawn_mm).max(0.0);
    let half_chord = (drawn_mm * drawn_mm - distance * distance).max(0.0).sqrt();
    let slant = if aim.from == aim.to {
        1.0
    } else {
        let across = direction.cross((aim.to - aim.from).normalize_or_zero());
        across.length().max(LEAST_SLANT)
    };
    (miss <= reach || off_mm <= reach).then(|| Met {
        part: aim.part,
        along_mm,
        enters_mm: along_mm - half_chord / slant,
        off_aim: share_of(miss),
        off_drawn: share_of(off_mm),
    })
}

/// Which of two parts at the same distance is the one that was meant: the smaller target.
fn rank(part: Part) -> u8 {
    match part {
        Part::Tip(_) | Part::Foot => 0,
        Part::Branch(_) | Part::Trunk => 1,
    }
}

/// Where the ray from `from` along the unit vector `direction` comes closest to the segment
/// `top`..`bottom`: how far along the ray, how far apart there, mm, and the share of the segment
/// down it.
fn closest_approach(from: Vec3, direction: Vec3, top: Vec3, bottom: Vec3) -> (f32, f32, f32) {
    let at = |along: f32| from + direction * along;
    let segment = bottom - top;
    let offset = from - top;
    let length_sq = segment.length_squared();
    let ray_offset = direction.dot(offset);
    if length_sq < PARALLEL_EPSILON {
        let along = (-ray_offset).max(0.0);
        return (along, at(along).distance(top), 0.0);
    }
    let segment_offset = segment.dot(offset);
    let projection = direction.dot(segment);
    let denominator = length_sq - projection * projection;
    let along = if denominator > PARALLEL_EPSILON {
        ((projection * segment_offset - ray_offset * length_sq) / denominator).max(0.0)
    } else {
        0.0
    };
    let share = ((projection * along + segment_offset) / length_sq).clamp(0.0, 1.0);
    let along = (share * projection - ray_offset).max(0.0);
    (along, at(along).distance(top + segment * share), share)
}

#[cfg(test)]
mod tests;
