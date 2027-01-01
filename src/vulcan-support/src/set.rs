// SPDX-License-Identifier: AGPL-3.0-only
//! All the supports of one body and what the step that made them found.

use glam::{DAffine3, DMat4};
use serde::{Deserialize, Serialize};
use vulcan_geom::Spot;

use crate::fins::Fin;
use crate::groups::{Group, SupportType};
use crate::tree::SupportTree;

/// The slab under the feet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Raft {
    /// Each support stands on its own foot.
    None,
    /// One plate under all the feet.
    Plate {
        /// Thickness, mm.
        thickness_mm: f32,
    },
    /// Strips that join the feet.
    Strips {
        /// Thickness, mm.
        thickness_mm: f32,
    },
}

/// The thin struts between tall trunks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Braces {
    /// No braces.
    None,
    /// Struts that go from one trunk to the next and back.
    Zigzag {
        /// The height above which trunks are braced, mm.
        from_mm: f32,
    },
    /// Struts that cross between two trunks.
    Cross {
        /// The height above which trunks are braced, mm.
        from_mm: f32,
    },
}

/// What all the supports of a body share.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Base {
    /// How far the model is raised off the plate, mm.
    pub lift_mm: f32,
    /// The slab under the feet.
    pub raft: Raft,
    /// The struts between tall trunks.
    pub braces: Braces,
    /// Whether a support may stand on the model.
    pub on_model: bool,
}

impl Base {
    /// The raft that is built: none where the lift leaves no room for it under the model.
    pub fn raft(&self) -> Raft {
        match self.raft {
            Raft::Plate { thickness_mm } | Raft::Strips { thickness_mm }
                if self.lift_mm < thickness_mm =>
            {
                Raft::None
            }
            raft => raft,
        }
    }
}

/// What put a tip where it is. `pass` counts the support steps that ran before the one that made
/// the tip, as steps can be chained.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Maker {
    /// A rule of the step's list.
    Rule {
        /// The support steps before the one that made the tip.
        pass: u16,
        /// The number of the rule.
        rule: u32,
    },
    /// A hand edit.
    Hand {
        /// The support steps before the one that made the tip.
        pass: u16,
        /// The number of the edit.
        edit: u32,
    },
}

/// Where a support touches the model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tip {
    /// The place on the model, in imported coordinates.
    pub spot: Spot,
    /// What put it there.
    pub maker: Maker,
    /// Whether it stands on an island and so may be what holds it. Only a rule's tip says so. A saved
    /// tip without this mark counts as one that does, so that it is not taken away.
    #[serde(default = "unmarked")]
    pub island: bool,
}

/// What [`Tip::island`] is where a saved tip does not say.
const fn unmarked() -> bool {
    true
}

/// A brace put by hand: it joins the trunks of two tips.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HandBrace {
    /// Index of one tip in [`SupportSet::tips`].
    pub first: usize,
    /// Index of the other.
    pub second: usize,
}

/// Why a spot got no support.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum NoStand {
    /// The surface was not there.
    NoSurface,
    /// There was no room for the support beside the model.
    NoRoom,
    /// There was nothing below to stand on.
    NothingBelow,
}

/// A spot a rule found and could not support.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Unreached {
    /// The spot, in imported coordinates.
    pub spot: Spot,
    /// Why it got no support.
    pub why: NoStand,
}

/// What one rule did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleResult {
    /// The number of the rule.
    pub rule: u32,
    /// How many tips it placed.
    pub tips: u32,
    /// The spots it could not support.
    pub unreached: Vec<Unreached>,
    /// How many fins it placed.
    pub fins: u32,
    /// The lit area of the walls of its fins at the height of the plate, mm2.
    pub fin_layer_mm2: f32,
}

/// Why a hand edit, or a part of one, could not be done.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum LostWhy {
    /// The surface was not there.
    NoSurface,
    /// No support has a tip at the spot.
    NoSupport,
    /// There was no room for the support.
    NoRoom,
}

/// How one hand edit fared.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum EditState {
    /// Done where it was put.
    Held,
    /// Done at a place near where it was put.
    Moved {
        /// How far from there, mm.
        by_mm: f32,
    },
    /// Not done in full.
    Lost {
        /// How many of the edit's parts were not done.
        lost: u32,
        /// How many parts the edit has.
        of: u32,
        /// Why.
        why: LostWhy,
    },
}

/// The state of one hand edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditResult {
    /// The number of the edit.
    pub edit: u32,
    /// How it fared.
    pub state: EditState,
    /// The parts of the edit that were not done, each by its place in the edit: the entry of its
    /// list, 0 for the support and 1 for the target of a moved tip, 0 and 1 for the ends of a
    /// brace.
    pub lost: Vec<u32>,
    /// The tips of the supports that the edit left with nothing to stand on.
    pub dropped: Vec<Spot>,
    /// The spot of each tip that the edit was done to, as it was before the edit, by the place in
    /// the edit of the part that names it.
    pub taken: Vec<(u32, Spot)>,
    /// For a drawn fin how much of its line has no wall, as [`Fin::missing_mm`] says, else 0.
    pub missing_mm: f32,
}

/// The description of the supports of a body. Lengths are mm in the coordinates the step worked
/// in: the plate's directions, height from the plate, sideways position left out. Spots are in
/// imported coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupportSet {
    /// What all the supports share.
    pub base: Base,
    /// How many support steps have run.
    pub passes: u16,
    /// The support types that come with the supports.
    pub types: Vec<SupportType>,
    /// What the trees are built to.
    pub groups: Vec<Group>,
    /// Where the supports touch the model.
    pub tips: Vec<Tip>,
    /// The supports.
    pub trees: Vec<SupportTree>,
    /// The braces put by hand.
    pub braces: Vec<HandBrace>,
    /// The fins.
    pub fins: Vec<Fin>,
    /// What each rule of the step that gave this set did; empty in the results of other steps.
    pub rules: Vec<RuleResult>,
    /// How each edit of the step that gave this set fared; empty in the results of other steps.
    pub edits: Vec<EditResult>,
    /// For each tree, where its faces end in the mesh; the fins, the braces and the raft follow.
    pub tree_ends: Vec<u32>,
    /// For each fin, where its faces end in the mesh; the fins follow the trees.
    pub fin_ends: Vec<u32>,
}

impl SupportSet {
    /// The same set with its trees and fins put through `matrix`. Spots stay as they are, being in
    /// imported coordinates.
    #[must_use]
    pub fn moved(&self, matrix: &DAffine3) -> SupportSet {
        let matrix = DMat4::from(*matrix).as_mat4();
        SupportSet {
            trees: self.trees.iter().map(|tree| tree.moved(matrix)).collect(),
            fins: self.fins.iter().map(|fin| fin.moved(matrix)).collect(),
            ..self.clone()
        }
    }

    /// Index of the tree that carries the tip `tip`.
    pub fn tree_of(&self, tip: usize) -> Option<usize> {
        self.trees
            .iter()
            .position(|tree| tree.points().any(|point| point == tip))
    }

    /// Removes the tips that no tree uses, the groups that neither a tree nor a fin uses and the braces that lose a tip with them,
    /// and renumbers the rest.
    pub fn drop_unused(&mut self) {
        let mut tip_used = vec![false; self.tips.len()];
        let mut group_used = vec![false; self.groups.len()];
        for tree in &self.trees {
            for tip in tree.points() {
                tip_used[tip] = true;
            }
            group_used[usize::from(tree.group())] = true;
            for node in 0..tree.nodes().len() {
                group_used[usize::from(tree.head_group(node))] = true;
            }
        }
        for fin in &self.fins {
            group_used[usize::from(fin.group)] = true;
        }
        let gone_tips: Vec<usize> = (0..self.tips.len()).filter(|tip| !tip_used[*tip]).collect();
        let gone_groups: Vec<u16> = (0..self.groups.len())
            .filter(|group| !group_used[*group])
            .map(|group| group as u16)
            .collect();

        let mut used = tip_used.iter();
        self.tips.retain(|_| used.next() == Some(&true));
        let mut used = group_used.iter();
        self.groups.retain(|_| used.next() == Some(&true));
        for tree in &mut self.trees {
            tree.close_up_points(&gone_tips);
            tree.close_up_groups(&gone_groups);
        }
        for fin in &mut self.fins {
            fin.group -= gone_groups.partition_point(|&before| before < fin.group) as u16;
        }
        self.braces
            .retain(|brace| tip_used[brace.first] && tip_used[brace.second]);
        for brace in &mut self.braces {
            for tip in [&mut brace.first, &mut brace.second] {
                *tip -= gone_tips.partition_point(|before| before < tip);
            }
        }
    }
}

#[cfg(test)]
mod tests;
