// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Mending the trees whose bodies meet the model.

use super::carriers::{Carriers, THICKER_BY_MM, meeting_on};
use super::grow_one;
use super::small::small_pillar;
use crate::clear::{Beam, clear};
use crate::column::Column;
use crate::groups::Shape;
use crate::mesher::{Fault, faults, is_small, sound};
use crate::placed::Placed;
use crate::profile::{Profiles, SMALL_DIAMETER_MM};
use crate::tree::{Landing, SupportTree};
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use vulcan_task::{Cancelled, TaskContext};

/// How many trees one worker looks for seats for between two looks at whether the task is
/// cancelled.
const TREES_AT_ONCE: usize = 16;

/// Runs every small pillar on the model into a wider support with room in reach, no further off
/// than the part under it, thin all the way up; asked last of all groups.
pub(super) fn stand_small_pillars_on_supports(
    forest: &mut [SupportTree],
    carriers: &mut Carriers,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    task: &TaskContext,
) -> Result<(), Cancelled> {
    let found = task.map_chunks(forest, TREES_AT_ONCE, |_, trees| {
        trees
            .iter()
            .map(|tree| seats(tree, carriers, placed, profiles))
            .collect::<Vec<_>>()
    })?;
    // In order, so which pillar a full support turns away does not depend on the threads.
    for (tree, seats) in forest.iter_mut().zip(found.into_iter().flatten()) {
        let most = profiles.of(tree.group()).size.most_tips as usize;
        if let Some((host, seated)) = seats
            .into_iter()
            .find(|(host, _)| carriers.has_room(*host, 1, most))
        {
            *carriers.landed.entry(host).or_default() += 1;
            *tree = seated;
        }
    }
    Ok(())
}

/// Where small-pillar `tree` may stand on a support of `carriers`: the highest sound seat on each
/// tree in reach, highest first, each with the tree it stands on.
fn seats(
    tree: &SupportTree,
    carriers: &Carriers,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
) -> Vec<(usize, SupportTree)> {
    let profile = profiles.of(tree.group());
    let root = *tree.root();
    if profile.shape != Shape::Tree || root.is_leaf() || !is_small(tree, profile) {
        return Vec::new();
    }
    let radius_mm = (SMALL_DIAMETER_MM / 2.0).min(root.radius_mm);
    // A thin strut longer than the drop to the part sways and marks no less.
    let own_mm = root.position.distance(tree.landing().base);
    let mut highest: Vec<(usize, Vec3)> = Vec::new();
    for carrier in carriers
        .near(root.position)
        .into_iter()
        .map(|index| &carriers.all[index])
    {
        let Some(meet) = (carrier.radius_mm >= radius_mm + THICKER_BY_MM)
            .then(|| meeting_on(root.position, carrier, profile))
            .flatten()
            .filter(|meet| root.position.distance(*meet) <= own_mm)
        else {
            continue;
        };
        let strut = Beam {
            from: root.position,
            to: meet,
            from_radius_mm: radius_mm,
            to_radius_mm: radius_mm,
        }
        .with_clearance(profile.size.distance_mm)
        .trimmed(radius_mm + profile.size.distance_mm);
        if !clear(placed, &strut) {
            continue;
        }
        match highest.iter_mut().find(|(host, _)| *host == carrier.tree) {
            Some((_, best)) if best.z < meet.z => *best = meet,
            Some(_) => {}
            None => highest.push((carrier.tree, meet)),
        }
    }
    highest.sort_by(|a, b| b.1.z.total_cmp(&a.1.z));
    highest
        .into_iter()
        .map(|(host, meet)| {
            let mut moved = tree.clone();
            moved.set_radius_mm(radius_mm);
            moved.stand_on(Landing {
                base: meet,
                on_model: true,
                pad_offset: Vec2::ZERO,
                pad_cut: None,
                on_support: true,
                in_plate: false,
            });
            (host, moved)
        })
        .filter(|(_, moved)| sound(moved, profiles, placed))
        .collect()
}

/// `trees` with every tree whose bodies meet the model past their tips mended: faulty heads stand
/// alone, a trunk splits at its lowest joint, after [`MAX_REGROWS`] tip by tip.
pub(super) fn only_sound(
    trees: Vec<SupportTree>,
    columns: &[Column],
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    carriers: &Carriers,
    task: &TaskContext,
) -> Result<Vec<SupportTree>, Cancelled> {
    let mender = Mender {
        columns: columns
            .iter()
            .map(|column| (column.point, *column))
            .collect(),
        placed,
        profiles,
        carriers,
        task,
    };
    // Rounds in the order a queue would take them: each tree of a round is mended on its own,
    // so a round runs at once and what it keeps and regrows is joined in order.
    let mut kept = Vec::with_capacity(trees.len());
    let mut round: Vec<SupportTree> = trees;
    for regrown in 0..=MAX_REGROWS {
        let mended = task.map_chunks(&round, 1, |_, one| mender.mend(&one[0], regrown))?;
        round = Vec::new();
        for mended in mended {
            let (sound, again) = mended?;
            kept.extend(sound);
            round.extend(again);
        }
    }
    Ok(kept)
}

/// What stands as it is, and what is to be checked again.
type Mended = (Vec<SupportTree>, Vec<SupportTree>);

/// What a tree that failed is grown again from.
struct Mender<'a> {
    columns: HashMap<usize, Column>,
    placed: &'a Placed<'a>,
    profiles: Profiles<'a>,
    carriers: &'a Carriers,
    task: &'a TaskContext,
}

impl Mender<'_> {
    /// `tree` as it stands if sound, else what stands in its place and what is to be checked
    /// again, `regrown` times grown already.
    fn mend(&self, tree: &SupportTree, regrown: u32) -> Result<Mended, Cancelled> {
        let Some(fault) = faults(tree, self.profiles, self.placed) else {
            return Ok((vec![tree.clone()], Vec::new()));
        };
        let points: Vec<usize> = tree.points().collect();
        if points.len() < 2 {
            return Ok((Vec::new(), Vec::new()));
        }
        if regrown >= MAX_REGROWS {
            return Ok((self.each_alone(&points)?, Vec::new()));
        }
        let (sound, regrow) = match fault {
            Fault::Trunk => (Vec::new(), halves(tree)),
            Fault::Heads(heads) => {
                let alone = self.each_alone(&heads)?;
                let rest = points
                    .into_iter()
                    .filter(|point| !heads.contains(point))
                    .collect();
                (alone, vec![rest])
            }
        };
        let mut again = Vec::new();
        for group in &regrow {
            again.extend(self.grow(group)?);
        }
        Ok((sound, again))
    }

    /// [`Self::alone`] for each of `points`.
    fn each_alone(&self, points: &[usize]) -> Result<Vec<SupportTree>, Cancelled> {
        let mut trees = Vec::new();
        for &point in points {
            trees.extend(self.alone(point)?);
        }
        Ok(trees)
    }

    /// The trees the columns of `points` grow into together.
    fn grow(&self, points: &[usize]) -> Result<Vec<SupportTree>, Cancelled> {
        let columns: Vec<Column> = points
            .iter()
            .filter_map(|point| self.columns.get(point).copied())
            .collect();
        grow_one(
            &columns,
            self.placed,
            self.profiles,
            self.carriers,
            self.task,
        )
    }

    /// The column of `point` grown on its own if that is sound, else a small pillar holding it.
    fn alone(&self, point: usize) -> Result<Vec<SupportTree>, Cancelled> {
        let mut grown = self.grow(&[point])?;
        grown.retain(|tree| sound(tree, self.profiles, self.placed));
        if grown.is_empty()
            && let Some(column) = self.columns.get(&point)
        {
            grown.extend(small_pillar(
                column.contact,
                point,
                column.group,
                self.placed,
                self.profiles,
            ));
        }
        Ok(grown)
    }
}

/// The points under each branch of the lowest joint of `tree`, where it splits in two.
fn halves(tree: &SupportTree) -> Vec<Vec<usize>> {
    let nodes = tree.nodes();
    let children = |of: usize| -> Vec<usize> {
        (0..nodes.len())
            .filter(|&node| nodes[node].parent == Some(of))
            .collect()
    };
    let mut joint = tree.root_index();
    let mut below = children(joint);
    while below.len() == 1 {
        joint = below[0];
        below = children(joint);
    }
    below
        .into_iter()
        .map(|branch| {
            let mut under = vec![branch];
            let mut index = 0;
            while index < under.len() {
                under.extend(children(under[index]));
                index += 1;
            }
            under
                .into_iter()
                .filter_map(|node| nodes[node].point)
                .collect()
        })
        .collect()
}

/// How many times a tree is grown again without the tips that made it unsound before it
/// is stood tip by tip instead.
const MAX_REGROWS: u32 = 3;
