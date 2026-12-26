// SPDX-License-Identifier: AGPL-3.0-only
//! What the drawing reads from a support set and the choice of its supports, kept until one of
//! them changes, so that a frame does not search the supports again.

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::Spot;
use vulcan_support::edit::find_tip;
use vulcan_support::{Maker, SupportSet};

#[cfg(test)]
mod tests;

/// The chosen supports of one set.
pub(super) struct Chosen {
    set: Arc<SupportSet>,
    frame: DAffine3,
    spots: Vec<Spot>,
    /// The tips of the chosen spots.
    pub(super) tips: Vec<usize>,
    /// The trees that carry them.
    pub(super) trees: Arc<BTreeSet<usize>>,
    /// The type all of them have, empty when they differ; none without a chosen support.
    pub(super) type_name: Option<String>,
}

/// The trees one maker's tips are in.
struct Made {
    set: Arc<SupportSet>,
    maker: Maker,
    trees: Arc<BTreeSet<usize>>,
}

#[derive(Default)]
pub(super) struct Kept {
    chosen: Option<Chosen>,
    made: Option<Made>,
}

/// The tree that carries each tip of `set`.
fn trees_of_tips(set: &SupportSet) -> Vec<Option<usize>> {
    let mut trees = vec![None; set.tips.len()];
    for (tree, support) in set.trees.iter().enumerate() {
        for tip in support.points() {
            trees[tip] = Some(tree);
        }
    }
    trees
}

/// The type every one of `tips` has, or an empty name when they differ.
fn common_type(set: &SupportSet, trees: &[Option<usize>], tips: &[usize]) -> Option<String> {
    let mut names = tips.iter().filter_map(|&tip| {
        let tree = &set.trees[trees[tip]?];
        let node = tree
            .nodes()
            .iter()
            .position(|node| node.point == Some(tip))?;
        let group = &set.groups[usize::from(tree.head_group(node))];
        Some(group.size.name.as_str())
    });
    let first = names.next()?;
    let same = names.all(|other| other == first);
    Some(if same { first } else { "" }.to_owned())
}

impl Kept {
    /// What is chosen of `set` by `spots`; `frame` takes imported coordinates to the plate.
    pub(super) fn chosen(
        &mut self,
        set: &Arc<SupportSet>,
        frame: DAffine3,
        spots: &[Spot],
    ) -> &Chosen {
        let kept = self.chosen.take().filter(|kept| {
            Arc::ptr_eq(&kept.set, set) && kept.frame == frame && kept.spots == spots
        });
        self.chosen.insert(kept.unwrap_or_else(|| {
            let found = spots.iter();
            let tips: Vec<usize> = found
                .filter_map(|&spot| find_tip(set, spot, &frame).map(|(tip, _)| tip))
                .collect();
            let trees = trees_of_tips(set);
            Chosen {
                set: Arc::clone(set),
                frame,
                spots: spots.to_vec(),
                trees: Arc::new(tips.iter().filter_map(|&tip| trees[tip]).collect()),
                type_name: common_type(set, &trees, &tips),
                tips,
            }
        }))
    }

    /// The trees of `set` that carry a tip of `maker`.
    pub(super) fn made_by(&mut self, set: &Arc<SupportSet>, maker: Maker) -> Arc<BTreeSet<usize>> {
        let kept = self
            .made
            .take()
            .filter(|kept| Arc::ptr_eq(&kept.set, set) && kept.maker == maker);
        let kept = self.made.insert(kept.unwrap_or_else(|| {
            let trees = trees_of_tips(set);
            let tips = set.tips.iter().zip(trees);
            let trees = tips
                .filter(|(tip, _)| tip.maker == maker)
                .filter_map(|(_, tree)| tree)
                .collect();
            Made {
                set: Arc::clone(set),
                maker,
                trees: Arc::new(trees),
            }
        }));
        Arc::clone(&kept.trees)
    }
}
