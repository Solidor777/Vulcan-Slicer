// SPDX-License-Identifier: AGPL-3.0-only
//! The description of the supports under a model: what each one is built to, where it touches the
//! model, the trees that carry the tips down, the braces between them and what the step that made
//! them found.

mod base;
pub mod branch;
mod buckets;
mod clear;
mod clearances;
pub mod column;
pub mod edit;
pub mod find;
#[cfg(test)]
mod fixtures;
mod groups;
pub mod mesher;
mod pad;
pub mod pick;
pub mod placed;
pub mod profile;
mod raft;
pub mod rules;
mod set;
mod tree;

vulcan_prof::group!(pub(crate) SUPPORT, "support");

pub use buckets::Buckets;
pub use groups::{Group, Shape, SupportType};
pub use set::{
    Base, Braces, EditResult, EditState, HandBrace, LostWhy, Maker, NoStand, Raft, RuleResult,
    SupportSet, Tip, Unreached,
};
pub use tree::{Landing, PAD_SECTORS, PadCut, SupportTree, TreeNode};
