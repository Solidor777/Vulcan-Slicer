// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Which support or fin a ray meets, which tips a grab stands for and which supports and fins are
//! inside a region of the view.
//!
//! Source: Encrust, which takes the support whose drawn width the ray enters first, else the one
//! it passes nearest on screen, and then its part by a wider aim. Chosen because a thin support
//! can be taken without a click being lost to a wider one behind it. A fin is taken as the upright
//! sheet under its edge, as thick as its wall, which is what a ray can meet of it.

use glam::Vec3;

use crate::edit::sizes;
use crate::fins::{Fin, Station};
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

/// How far apart the points of a trunk or a wall looked at by [`in_view`] and [`fins_in_view`]
/// are, mm.
const SAMPLE_MM: f32 = 0.5;

/// How much of a fin's line at each end is taken as that end, mm; a third of a line shorter than
/// three times this.
const END_MM: f32 = 3.0;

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

/// Which piece of a fin a ray met.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinPart {
    /// An end, by its place in [`Fin::ends`]: 0 or 1.
    End(usize),
    /// The rest of the line.
    Middle,
}

/// What a ray met of all that holds the model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grabbed {
    /// A support.
    Support(Grab),
    /// A fin.
    Fin {
        /// Index of the fin in the set.
        fin: usize,
        /// The piece of it.
        part: FinPart,
        /// How far along the ray it was met, mm.
        along_mm: f32,
    },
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

/// The support or fin the ray from `from` along `direction` takes: of the two the one it meets
/// first. `slack_mm` gives how far the ray may pass a part and still take it, at a distance along
/// the ray. `beyond_mm` gives how far a point lies past each of the two sides of what the view
/// keeps, above 0 where it is cut away; each has to change evenly along any line. What is cut away
/// is not met.
pub fn grabbed(
    set: &SupportSet,
    from: Vec3,
    direction: Vec3,
    slack_mm: impl Fn(f32) -> f32,
    beyond_mm: impl Fn(Vec3) -> [f32; 2],
) -> Option<Grabbed> {
    let support = grab(set, from, direction, &slack_mm, &beyond_mm);
    let direction = direction.normalize_or_zero();
    let fin = set
        .fins
        .iter()
        .enumerate()
        .filter_map(|(index, fin)| {
            let half_mm = set.groups[usize::from(fin.group)].size.trunk_mm / 2.0;
            let met = meet_fin(fin, half_mm, from, direction, &slack_mm, &beyond_mm)?;
            Some((index, met))
        })
        .min_by(|(_, a), (_, b)| {
            a.off
                .total_cmp(&b.off)
                .then_with(|| a.along_mm.total_cmp(&b.along_mm))
        });
    match fin {
        Some((index, met)) if support.is_none_or(|grab| met.along_mm < grab.along_mm) => {
            Some(Grabbed::Fin {
                fin: index,
                part: met.part,
                along_mm: met.along_mm,
            })
        }
        _ => support.map(Grabbed::Support),
    }
}

/// The part of a support the ray takes, as [`grabbed`] reads its arguments.
fn grab(
    set: &SupportSet,
    from: Vec3,
    direction: Vec3,
    slack_mm: impl Fn(f32) -> f32,
    beyond_mm: impl Fn(Vec3) -> [f32; 2],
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

/// The fins with a point of their walls `inside`, in order.
pub fn fins_in_view(set: &SupportSet, inside: impl Fn(Vec3) -> bool) -> Vec<usize> {
    let seen = |station: &Station| {
        let (top, base) = (station.top, station.top.with_z(0.0));
        let steps = (top.z / SAMPLE_MM).ceil().max(1.0) as u32;
        (0..=steps).any(|step| inside(top.lerp(base, step as f32 / steps as f32)))
    };
    set.fins
        .iter()
        .enumerate()
        .filter(|(_, fin)| {
            fin.pieces
                .iter()
                .any(|piece| piece.stations.iter().any(seen))
        })
        .map(|(index, _)| index)
        .collect()
}

/// How a ray passes a fin: the miss as a share of the slack there.
struct MetFin {
    part: FinPart,
    along_mm: f32,
    off: f32,
}

/// How the ray passes `fin`, a wall `half_mm` to each side of its middle; `None` past the slack.
fn meet_fin(
    fin: &Fin,
    half_mm: f32,
    from: Vec3,
    direction: Vec3,
    slack_mm: &impl Fn(f32) -> f32,
    beyond_mm: &impl Fn(Vec3) -> [f32; 2],
) -> Option<MetFin> {
    // The fin's line as seen from above runs through the tops of its stations in order.
    let tops: Vec<Vec3> = fin
        .pieces
        .iter()
        .flat_map(|piece| piece.stations.iter().map(|station| station.top))
        .collect();
    let mut gone = vec![0.0];
    for pair in tops.windows(2) {
        let step = pair[0].truncate().distance(pair[1].truncate());
        gone.push(gone[gone.len() - 1] + step);
    }
    let long = gone[gone.len() - 1];

    let mut best: Option<(f32, f32, f32)> = None;
    let mut first = 0;
    for piece in &fin.pieces {
        for (at, pair) in piece.stations.windows(2).enumerate() {
            let (a, b) = (pair[0].top, pair[1].top);
            let sheet = shown_sheet([a.with_z(0.0), b.with_z(0.0), b, a], beyond_mm);
            let Some((along_mm, distance, point)) = nearest_on(from, direction, &sheet) else {
                continue;
            };
            let reach = slack_mm(along_mm).max(0.0);
            let miss = (distance - half_mm).max(0.0);
            if miss > reach {
                continue;
            }
            let off = if reach > 0.0 { miss / reach } else { miss };
            if best.is_none_or(|best| (off, along_mm) < (best.0, best.1)) {
                let way = (b - a).truncate();
                let share = (point - a).truncate().dot(way) / way.length_squared();
                let index = first + at;
                let place = gone[index] + (gone[index + 1] - gone[index]) * share.clamp(0.0, 1.0);
                best = Some((off, along_mm, place));
            }
        }
        first += piece.stations.len();
    }

    let (off, along_mm, place) = best?;
    let end_mm = END_MM.min(long / 3.0);
    let part = if place < end_mm {
        FinPart::End(0)
    } else if place > long - end_mm {
        FinPart::End(1)
    } else {
        FinPart::Middle
    };
    Some(MetFin {
        part,
        along_mm,
        off,
    })
}

/// The corners of what the view shows of the flat convex `sheet`, by the clipping of Sutherland
/// and Hodgman against one side of what is kept after the other, chosen because each side cuts
/// away one half of space.
fn shown_sheet(sheet: [Vec3; 4], beyond_mm: &impl Fn(Vec3) -> [f32; 2]) -> Vec<Vec3> {
    let mut shown = sheet.to_vec();
    for side in 0..2 {
        let held = std::mem::take(&mut shown);
        for (index, &here) in held.iter().enumerate() {
            let next = held[(index + 1) % held.len()];
            let (near, far) = (beyond_mm(here)[side], beyond_mm(next)[side]);
            if near <= 0.0 {
                shown.push(here);
            }
            if (near <= 0.0) != (far <= 0.0) {
                shown.push(here.lerp(next, near / (near - far)));
            }
        }
    }
    shown
}

/// Where the ray comes closest to the upright convex `sheet`: how far along the ray, how far
/// apart there, mm, and the point of the sheet. `None` for a sheet with no corner.
fn nearest_on(from: Vec3, direction: Vec3, sheet: &[Vec3]) -> Option<(f32, f32, Vec3)> {
    let edges = || (0..sheet.len()).map(|at| (sheet[at], sheet[(at + 1) % sheet.len()]));
    // The sheet is upright, so the widest of its level extents gives its plane.
    let origin = *sheet.first()?;
    let level = sheet
        .iter()
        .map(|&corner| (corner - origin).truncate())
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?;
    let normal = level.perp().normalize_or_zero().extend(0.0);
    let facing = direction.dot(normal);
    if facing.abs() > PARALLEL_EPSILON {
        let along = (origin - from).dot(normal) / facing;
        let point = from + direction * along;
        let sides = edges().map(|(a, b)| (b - a).cross(point - a).dot(normal));
        let (left, right) = sides.fold((true, true), |(left, right), side| {
            (left && side >= 0.0, right && side <= 0.0)
        });
        if along >= 0.0 && (left || right) {
            return Some((along, 0.0, point));
        }
    }
    edges()
        .map(|(a, b)| {
            let (along, distance, share) = closest_approach(from, direction, a, b);
            (along, distance, a.lerp(b, share))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.total_cmp(&b.0)))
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
fn shown(aim: Aim, beyond_mm: &impl Fn(Vec3) -> [f32; 2]) -> Option<Aim> {
    (0..2).try_fold(aim, |aim, side| clipped(aim, |at| beyond_mm(at)[side]))
}

/// What one side of what the view keeps leaves of `aim`, with `beyond_mm` how far a point lies
/// past that side.
fn clipped(mut aim: Aim, beyond_mm: impl Fn(Vec3) -> f32) -> Option<Aim> {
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
