// SPDX-License-Identifier: AGPL-3.0-only
//! What the drawing reads from a support set and the choice of its supports and fins, kept until
//! one of them changes, so that a frame does not search the set again.

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::Spot;
use vulcan_support::edit::{find_fin, find_tip};
use vulcan_support::{Maker, SupportSet};

#[cfg(test)]
mod tests;

/// Some supports and fins of a set, by their places in it.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Marked {
    pub(super) trees: BTreeSet<usize>,
    pub(super) fins: BTreeSet<usize>,
}

impl Marked {
    pub(super) fn is_empty(&self) -> bool {
        self.trees.is_empty() && self.fins.is_empty()
    }
}

/// The chosen supports and fins of one set.
pub(super) struct Chosen {
    set: Arc<SupportSet>,
    frame: DAffine3,
    spots: Vec<Spot>,
    ends: Vec<[Spot; 2]>,
    /// The tips of the chosen spots.
    pub(super) tips: Vec<usize>,
    /// The fins of the chosen ends.
    pub(super) fins: Vec<usize>,
    /// The trees that carry the tips, and the fins.
    pub(super) marked: Arc<Marked>,
    /// The type all of them have, empty when they differ; none without a chosen support or fin.
    pub(super) type_name: Option<String>,
}

/// The trees one maker's tips are in, and its fins.
struct Made {
    set: Arc<SupportSet>,
    maker: Maker,
    marked: Arc<Marked>,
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

/// The type every one of `tips` and `fins` has, or an empty name when they differ.
fn common_type(
    set: &SupportSet,
    trees: &[Option<usize>],
    tips: &[usize],
    fins: &[usize],
) -> Option<String> {
    let of_tips = tips.iter().filter_map(|&tip| {
        let tree = &set.trees[trees[tip]?];
        let node = tree
            .nodes()
            .iter()
            .position(|node| node.point == Some(tip))?;
        let group = &set.groups[usize::from(tree.head_group(node))];
        Some(group.size.name.as_str())
    });
    let of_fins = fins.iter().map(|&fin| {
        let group = &set.groups[usize::from(set.fins[fin].group)];
        group.size.name.as_str()
    });
    let mut names = of_tips.chain(of_fins);
    let first = names.next()?;
    let same = names.all(|other| other == first);
    Some(if same { first } else { "" }.to_owned())
}

impl Kept {
    /// What is chosen of `set` by `spots` and `ends`; `frame` takes imported coordinates to the
    /// plate.
    pub(super) fn chosen(
        &mut self,
        set: &Arc<SupportSet>,
        frame: DAffine3,
        spots: &[Spot],
        ends: &[[Spot; 2]],
    ) -> &Chosen {
        let kept = self.chosen.take().filter(|kept| {
            Arc::ptr_eq(&kept.set, set)
                && kept.frame == frame
                && kept.spots == spots
                && kept.ends == ends
        });
        self.chosen.insert(kept.unwrap_or_else(|| {
            let found = spots.iter();
            let tips: Vec<usize> = found
                .filter_map(|&spot| find_tip(set, spot, &frame).map(|(tip, _)| tip))
                .collect();
            let found = ends.iter();
            let fins: Vec<usize> = found
                .filter_map(|&ends| find_fin(set, ends, &frame).map(|(fin, _)| fin))
                .collect();
            let trees = trees_of_tips(set);
            let marked = Marked {
                trees: tips.iter().filter_map(|&tip| trees[tip]).collect(),
                fins: fins.iter().copied().collect(),
            };
            Chosen {
                set: Arc::clone(set),
                frame,
                spots: spots.to_vec(),
                ends: ends.to_vec(),
                marked: Arc::new(marked),
                type_name: common_type(set, &trees, &tips, &fins),
                tips,
                fins,
            }
        }))
    }

    /// The trees of `set` that carry a tip of `maker`, and its fins of `maker`.
    pub(super) fn made_by(&mut self, set: &Arc<SupportSet>, maker: Maker) -> Arc<Marked> {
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
            let fins = set.fins.iter().enumerate();
            let fins = fins
                .filter(|(_, fin)| fin.maker == maker)
                .map(|(index, _)| index)
                .collect();
            Made {
                set: Arc::clone(set),
                maker,
                marked: Arc::new(Marked { trees, fins }),
            }
        }));
        Arc::clone(&kept.marked)
    }
}
