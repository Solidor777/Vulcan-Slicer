// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The points left without a support, each grown again alone from another head or contact.

use super::carriers::Carriers;
use super::grow_one;
use super::sound::only_sound;
use crate::column::{Column, column_at, moved, refitted_necks};
use crate::placed::Placed;
use crate::profile::Profiles;
use crate::tree::SupportTree;
use std::collections::HashSet;
use vulcan_task::{Cancelled, TaskContext};

/// Grows again alone each of `columns` no tree of `forest` carries, from a turned or cut head,
/// then a moved contact; the first sound one with room on what it stands on is kept.
pub(super) fn rescue(
    forest: &mut Vec<SupportTree>,
    columns: &[Column],
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    carriers: &mut Carriers,
    task: &TaskContext,
) -> Result<(), Cancelled> {
    let held: HashSet<usize> = forest.iter().flat_map(SupportTree::points).collect();
    let lost: Vec<&Column> = columns
        .iter()
        .filter(|column| !held.contains(&column.point))
        .collect();
    let tried = task.map_chunks(&lost, 1, |_, one| {
        rescued(one[0], placed, profiles, carriers, task)
    })?;
    // In order: a rescue running into a support the ones before it filled is grown once more.
    for (column, trees) in lost.into_iter().zip(tried) {
        let trees = match trees? {
            Some(trees) if fits_on(&trees, carriers, profiles) => Some(trees),
            Some(_) => rescued(column, placed, profiles, carriers, task)?,
            None => None,
        };
        if let Some(trees) = trees {
            carriers.take(&trees, profiles);
            forest.extend(trees);
        }
    }
    Ok(())
}

/// The trees `column` grows into on its own from the first head or contact that stands sound.
fn rescued(
    column: &Column,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    carriers: &Carriers,
    task: &TaskContext,
) -> Result<Option<Vec<SupportTree>>, Cancelled> {
    let Column {
        point,
        group,
        contact,
        ..
    } = *column;
    let profile = profiles.of(group);
    let turned = refitted_necks(placed, contact, profile).map(|neck| (contact, neck));
    for head in turned.chain(moved(placed, contact, profile)) {
        task.check()?;
        let refit = column_at(placed, point, group, head, profile);
        let trees = grow_one(&[refit], placed, profiles, carriers, task)?;
        let trees = only_sound(trees, &[refit], placed, profiles, carriers, task)?;
        if trees
            .iter()
            .any(|tree| tree.points().any(|held| held == point))
        {
            return Ok(Some(trees));
        }
    }
    Ok(None)
}

/// Whether every tree of `trees` standing on a support of `carriers` has room on it.
fn fits_on(trees: &[SupportTree], carriers: &Carriers, profiles: Profiles<'_>) -> bool {
    trees.iter().all(|tree| {
        let most = profiles.of(tree.group()).size.most_tips as usize;
        carriers
            .host_of(tree)
            .is_none_or(|host| carriers.has_room(host, tree.tip_count(), most))
    })
}
