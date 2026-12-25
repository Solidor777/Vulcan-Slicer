// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! A new footing for a support whose foot a moved tip can no longer reach.

use crate::column::{LAST_RESORT_SLOPE_DEG, landing_within};
use crate::placed::Placed;
use crate::profile::SupportProfile;
use crate::tree::{SupportTree, TreeNode};

/// The head of the tip at node `leaf` of `tree` on a trunk straight under its neck; `None` for a
/// support of several tips, whose foot holds the others, and where nothing under the neck takes a
/// trunk.
pub(super) fn stood_under(
    tree: &SupportTree,
    leaf: usize,
    placed: &Placed<'_>,
    profile: &SupportProfile,
) -> Option<SupportTree> {
    if tree.tip_count() > 1 {
        return None;
    }
    let head = tree.nodes()[leaf];
    let mut nodes = vec![head];
    if let Some(neck) = head.parent {
        nodes[0].parent = Some(1);
        nodes.push(TreeNode {
            parent: None,
            ..tree.nodes()[neck]
        });
    }
    let root = nodes.len() - 1;
    let stood = landing_within(
        placed,
        nodes[root].position,
        nodes[root].radius_mm,
        1,
        profile,
        LAST_RESORT_SLOPE_DEG,
    )
    .ok()?;
    let mut under = SupportTree::new(nodes, root, stood);
    under.settle(tree.group());
    Some(under)
}
