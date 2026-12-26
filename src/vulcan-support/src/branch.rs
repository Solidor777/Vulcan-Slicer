// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Trees: supports stood under their points and joined on the way down.
//!
//! Source: Encrust, which stands a front under every head and joins the pair of fronts that meets
//! highest until none can meet. Chosen because it starts from the columns a lone support stands
//! by, so a tip that joins nothing still has a way down, and because the order of its merges alone
//! settles the result, however many workers judge them.

use std::collections::HashMap;

use glam::Vec3;
use vulcan_task::{Cancelled, TaskContext};

use crate::SUPPORT;
use crate::base::braceable;
use crate::buckets::Buckets;
use crate::clear::{Beam, clear};
use crate::column::{
    Column, LAST_RESORT_SLOPE_DEG, MAX_LEAN_PER_DROP, SupportPoint, columns, has_head, landing,
    landing_within,
};
use crate::groups::Shape;
use crate::placed::Placed;
use crate::profile::{BRACE_SPAN_MM, JOIN_DISTANCE_MM, Profiles, SupportProfile};
use crate::set::NoStand;
use crate::tree::{Landing, SupportTree, TreeNode};

pub(crate) mod carriers;
mod ground;
mod harvest;
mod merge;
mod rescue;
mod shortcut;
mod small;
mod sound;
mod speculate;
use carriers::{Carriers, THICKER_BY_MM};
use rescue::rescue;
use small::tidy_small_pillars;
use sound::{only_sound, stand_small_pillars_on_supports};

/// Two tips this close together stand in the same place, and the direction between them
/// carries no information. Well under one pixel of any panel.
const SAME_PLACE_MM: f32 = 1e-4;

/// The most branches that meet at one joint: past three a joint is a star of levers on one
/// point, and the next tip gets a joint of its own lower down.
const MOST_BRANCHES: usize = 3;

/// What [`grow`] made of a set of points.
#[derive(Debug, Clone, PartialEq)]
pub struct Grown {
    /// The trees. A tip's node names its point by the point's index.
    pub trees: Vec<SupportTree>,
    /// The points that found no stand, by index, each with why.
    pub failed: Vec<(usize, NoStand)>,
}

/// Stands a support under each of `points` and merges those of tree-shaped groups into shared
/// trunks, highest meeting point first; groups of one trunk width grow together, thickest first.
///
/// A new tree of a tree-shaped group may run into a trunk of `beside`, or of a thicker new tree,
/// that is at least 0.05 mm wider than what joins it. The trees of `beside` name their groups in
/// `profiles`. Vertical and angled groups stand one tree under each point, joined to nothing.
pub fn grow(
    points: &[SupportPoint],
    beside: &[SupportTree],
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    task: &TaskContext,
) -> Result<Grown, Cancelled> {
    vulcan_prof::scope!(SUPPORT, "grow");
    let columns = columns(points, placed, profiles, task)?;
    let mut carriers = Carriers::new(JOIN_DISTANCE_MM);
    carriers.take(beside, profiles);
    let mut forest = Vec::new();
    for family in families(profiles) {
        let mine: Vec<Column> = columns
            .iter()
            .filter(|column| family.contains(&column.group))
            .copied()
            .collect();
        let mut trees = grow_one(&mine, placed, profiles, &carriers, task)?;
        // Before anything thinner is leant onto them: a trunk moved afterwards would
        // leave what joined it ending in the air.
        gather(&mut trees, &forest, placed, profiles);
        let trees = only_sound(trees, &mine, placed, profiles, &carriers, task)?;
        carriers.take(&trees, profiles);
        forest.extend(trees);
    }
    stand_small_pillars_on_supports(&mut forest, &mut carriers, placed, profiles, task)?;
    tidy_small_pillars(&mut forest, placed, profiles, task)?;
    rescue(&mut forest, &columns, placed, profiles, &mut carriers, task)?;
    forest.sort_by_key(SupportTree::group);

    let mut held = vec![false; points.len()];
    for point in forest.iter().flat_map(SupportTree::points) {
        held[point] = true;
    }
    let failed = columns
        .iter()
        .filter(|column| !held[column.point])
        .map(|column| {
            (
                column.point,
                column.landing.err().unwrap_or(NoStand::NoRoom),
            )
        })
        .collect();
    Ok(Grown {
        trees: forest,
        failed,
    })
}

/// The groups that grow together, thickest trunk first: the tree-shaped groups of one trunk
/// width, and each other group on its own.
fn families(profiles: Profiles<'_>) -> Vec<Vec<u16>> {
    let mut order: Vec<u16> = profiles.groups().map(|(group, _)| group).collect();
    order.sort_by(|a, b| {
        let width = |group: &u16| profiles.of(*group).pillar_radius_mm();
        width(b)
            .total_cmp(&width(a))
            .then_with(|| profiles.heavier_first(*a, *b))
    });
    let mut families: Vec<Vec<u16>> = Vec::new();
    for group in order {
        let profile = profiles.of(group);
        let joins = families.last().is_some_and(|family| {
            let first = profiles.of(family[0]);
            first.shape == Shape::Tree
                && profile.shape == Shape::Tree
                && first.pillar_radius_mm() - profile.pillar_radius_mm() < THICKER_BY_MM
        });
        match families.last_mut() {
            Some(family) if joins => family.push(group),
            _ => families.push(vec![group]),
        }
    }
    families
}

/// Grows one family's columns, each built to its own group's profile. A contact with no head is
/// held by a thin pillar or not at all.
fn grow_one(
    columns: &[Column],
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    carriers: &Carriers,
    task: &TaskContext,
) -> Result<Vec<SupportTree>, Cancelled> {
    let columns: Vec<Column> = columns
        .iter()
        .filter(|column| {
            has_head(column.contact, column.neck) || profiles.of(column.group).size.small_pillars
        })
        .copied()
        .collect();
    let joins = columns
        .iter()
        .all(|column| profiles.of(column.group).shape == Shape::Tree);
    if !joins {
        let mut trees = Vec::with_capacity(columns.len());
        for column in &columns {
            task.check()?;
            trees.extend(single(column, placed, profiles, carriers, task)?);
        }
        return Ok(trees);
    }
    let mut forest = Forest::seeded(&columns, profiles, carriers);
    forest.merge(placed, task)?;
    // Tips the model stands in the way of are bent aside before the second pass, so
    // that what they lean onto can share a trunk rather than stand alone.
    if forest.bend_blocked(placed, task)? {
        forest.merge(placed, task)?;
    }
    forest.shortcut(placed);
    forest.harvest(placed, task)
}

/// The support of one column of a vertical or angled group: as it stood, else straight down onto
/// a steeper face; a contact with no head gets what a front with nowhere to stand gets.
fn single(
    column: &Column,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    carriers: &Carriers,
    task: &TaskContext,
) -> Result<Option<SupportTree>, Cancelled> {
    if !has_head(column.contact, column.neck) {
        let forest = Forest::seeded(std::slice::from_ref(column), profiles, carriers);
        return Ok(forest.harvest(placed, task)?.pop());
    }
    let profile = profiles.of(column.group);
    let radius_mm = profile.pillar_radius_mm();
    let landing = column.landing.or_else(|_| {
        landing_within(
            placed,
            column.neck,
            radius_mm,
            1,
            profile,
            LAST_RESORT_SLOPE_DEG,
        )
    });
    Ok(landing.ok().map(|landing| {
        let tip = TreeNode {
            position: column.contact,
            radius_mm,
            parent: Some(1),
            point: Some(column.point),
            head: None,
        };
        let neck = TreeNode {
            position: column.neck,
            radius_mm,
            parent: None,
            point: None,
            head: None,
        };
        let mut tree = SupportTree::new(vec![tip, neck], 1, landing);
        tree.set_group(column.group);
        tree
    }))
}

/// How near a trunk that stood alone is brought to its neighbour, as a share of the
/// distance a brace spans: inside it with room to spare, and not on top of the other.
const GATHERED: f32 = 0.75;

/// Leans every tall tree-shaped trunk out of a brace's reach towards its nearest neighbour, a
/// knee within 45 degrees, until one reaches; `settled` trunks count as neighbours.
fn gather(
    trees: &mut [SupportTree],
    settled: &[SupportTree],
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
) {
    let at = |tree: &SupportTree| tree.root().position.truncate();
    let mut roots = braceable_roots(trees, settled, profiles);
    for index in 0..trees.len() {
        let tree = &trees[index];
        let profile = profiles.of(tree.group());
        let leans = profile.shape == Shape::Tree;
        if !leans || tree.landing().on_model || !braceable(tree, profile) {
            continue;
        }
        let reach = BRACE_SPAN_MM;
        // No further than a branch reaches: a trunk carried across a cavity to meet a
        // brace is a longer lever than the one the brace was to steady.
        let furthest = JOIN_DISTANCE_MM / 2.0;
        let here = at(tree);
        // Ties go to the lower index, so the buckets' order does not change a run.
        let nearest = roots
            .around(here)
            .filter(|key| **key != index)
            .map(|key| {
                (
                    *key,
                    at(trees
                        .get(*key)
                        .unwrap_or_else(|| &settled[*key - trees.len()])),
                )
            })
            .min_by(|(a, a_at), (b, b_at)| {
                (*a_at - here)
                    .length()
                    .total_cmp(&(*b_at - here).length())
                    .then(a.cmp(b))
            })
            .map(|(_, there)| there);
        let Some(there) = nearest.filter(|there| (*there - here).length() > reach) else {
            continue;
        };

        let step = (there - here) * (1.0 - reach * GATHERED / (there - here).length());
        if step.length() > furthest {
            continue;
        }
        let root = *tree.root();
        let knee = root.position + step.extend(-step.length() / lean_per_drop(profile));
        let lean = Beam {
            from: root.position,
            to: knee,
            from_radius_mm: root.radius_mm,
            to_radius_mm: root.radius_mm,
        }
        .with_clearance(profile.size.distance_mm);
        let stands = landing(placed, knee, root.radius_mm, tree.tip_count(), profile)
            .ok()
            .filter(|landing| !landing.on_model && clear(placed, &lean));
        let Some(landing) = stands else {
            continue;
        };

        let mut leaning = tree.clone();
        leaning.lean_to(knee, root.radius_mm, landing);
        if braceable(&leaning, profile) {
            roots.retain_at(here, |key| *key != index);
            roots.insert(at(&leaning), index);
            trees[index] = leaning;
        }
    }
}

/// The roots of the braceable trees of `trees` then `settled`, each by its index in that order,
/// in buckets as wide as [`gather`] looks across: further than that, it leaves a trunk.
fn braceable_roots(
    trees: &[SupportTree],
    settled: &[SupportTree],
    profiles: Profiles<'_>,
) -> Buckets<usize> {
    let mut roots = Buckets::new(JOIN_DISTANCE_MM / 2.0 + BRACE_SPAN_MM * GATHERED);
    for (key, tree) in trees.iter().chain(settled).enumerate() {
        if braceable(tree, profiles.of(tree.group())) {
            roots.insert(tree.root().position.truncate(), key);
        }
    }
    roots
}

/// A tip or a trunk that has not been merged into anything yet.
#[derive(Debug, Clone, Copy)]
struct Front {
    position: Vec3,
    radius_mm: f32,
    /// How many tips hang off it, which is what its trunk's base is sized for.
    tips: usize,
    /// The group of the heaviest head it carries, which what is under it is built to.
    group: u16,
    node: usize,
    /// How many branches hang at `node`; a joint takes no more than [`MOST_BRANCHES`].
    branches: usize,
    alive: bool,
}

/// Every node placed so far, and which of them are still looking for a partner.
struct Forest<'a> {
    profiles: Profiles<'a>,
    nodes: Vec<TreeNode>,
    fronts: Vec<Front>,
    /// What thicker groups have stood, for a front to run into.
    carriers: &'a Carriers,
    /// The fronts that ran into a carrier, each with where: trees with no trunk of their
    /// own.
    landed: Vec<(usize, Landing)>,
    /// Tips this forest landed on each tree of `carriers`, on top of what trees stood before it did.
    carried: HashMap<usize, usize>,
    /// Fronts bucketed by plate square so a new one asks nine buckets; dead fronts stay and are
    /// skipped, so entries never exceed twice the number of tips.
    grid: Buckets<usize>,
}

impl<'a> Forest<'a> {
    /// One front per column, each at its contact. Every tip names its own group until
    /// the trees are cut, which is when the names their trunk took are forgotten.
    fn seeded(columns: &[Column], profiles: Profiles<'a>, carriers: &'a Carriers) -> Self {
        let mut forest = Self {
            profiles,
            nodes: Vec::with_capacity(columns.len()),
            fronts: Vec::with_capacity(columns.len()),
            carriers,
            landed: Vec::new(),
            carried: HashMap::default(),
            grid: Buckets::new(JOIN_DISTANCE_MM),
        };

        // A tip leaves the surface along its face's normal, so the contact and the neck are
        // two nodes, and what merges is the neck.
        for column in columns {
            let radius_mm = profiles.of(column.group).pillar_radius_mm();
            let headed = has_head(column.contact, column.neck);
            let contact = forest.nodes.len();
            forest.nodes.push(TreeNode {
                position: column.contact,
                radius_mm,
                parent: headed.then_some(contact + 1),
                point: Some(column.point),
                head: Some(column.group),
            });
            if headed {
                forest.nodes.push(TreeNode {
                    position: column.neck,
                    radius_mm,
                    parent: None,
                    point: None,
                    head: None,
                });
            }
            let node = forest.nodes.len() - 1;
            forest.push_front(Front {
                position: column.neck,
                radius_mm,
                tips: 1,
                group: column.group,
                node,
                branches: usize::from(headed),
                alive: true,
            });
        }
        forest
    }

    /// The profile what is under `front` is built to.
    fn profile(&self, front: usize) -> &'a SupportProfile {
        self.profiles.of(self.fronts[front].group)
    }

    fn push_front(&mut self, front: Front) -> usize {
        let index = self.fronts.len();
        self.grid.insert(front.position.truncate(), index);
        self.fronts.push(front);
        index
    }

    /// Every live front in the nine buckets around `index`, barring `index` itself.
    fn neighbours(&self, index: usize) -> Vec<usize> {
        self.grid
            .around(self.fronts[index].position.truncate())
            .copied()
            .filter(|&other| other != index && self.fronts[other].alive)
            .collect()
    }
}

/// Ground a leaning trunk (a knee or a strut into a thicker support) covers per mm it descends:
/// the type's steepest lean, never past 45 degrees.
fn lean_per_drop(profile: &SupportProfile) -> f32 {
    profile
        .size
        .steepest_lean_deg
        .to_radians()
        .tan()
        .min(MAX_LEAN_PER_DROP)
}

#[cfg(test)]
mod tests;
