// SPDX-License-Identifier: AGPL-3.0-only
//! Automatic placement of graph nodes, top to bottom.
//!
//! Layered drawing after K. Sugiyama, S. Tagawa and M. Toda, "Methods for visual understanding
//! of hierarchical system structures" (1981), with the median ordering of E. R. Gansner,
//! E. Koutsofios, S. C. North and K.-P. Vo, "A technique for drawing directed graphs" (1993).

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec2;

use crate::ObjectId;

#[cfg(test)]
mod tests;

/// The free space between a label and the next node of the same rank, in graph units.
const COLUMN_GAP: f64 = 24.0;
/// The free space between two ranks, in graph units.
const RANK_GAP: f64 = 32.0;

/// One node to place. Its name stands to its right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutNode {
    /// The object the node shows.
    pub id: ObjectId,
    /// The width and height of the node without its name, in graph units.
    pub size: DVec2,
    /// The width of the name beside the node, in graph units.
    pub label_width: f64,
    /// The top left corner of a node that stays where it is, in graph units.
    pub fixed: Option<DVec2>,
}

impl LayoutNode {
    /// The width of the node together with its name.
    fn width(&self) -> f64 {
        self.size.x + self.label_width
    }
}

/// The top left corner of every node of `nodes`, in graph units with y downwards.
///
/// Each of the `wires` leads from the first node to the second, both listed in `nodes`, and the
/// wires form no cycle. A node stands below every node that leads to it. A node with a fixed
/// position keeps it, and no other node or name covers it or its name.
pub fn tidy(nodes: &[LayoutNode], wires: &[(ObjectId, ObjectId)]) -> BTreeMap<ObjectId, DVec2> {
    let by_id: BTreeMap<ObjectId, &LayoutNode> = nodes.iter().map(|node| (node.id, node)).collect();
    let mut above: BTreeMap<ObjectId, BTreeSet<ObjectId>> = BTreeMap::new();
    for &(from, to) in wires {
        above.entry(to).or_default().insert(from);
    }
    let mut placed: BTreeMap<ObjectId, DVec2> = nodes
        .iter()
        .filter_map(|node| node.fixed.map(|at| (node.id, at)))
        .collect();
    let mut y = 0.0;
    for rank in ranks(&by_id, &above) {
        let height = rank.iter().map(|id| by_id[id].size.y).fold(0.0, f64::max);
        // Where each free node wants its left edge: centred under the median of those above.
        let mut order: Vec<(Option<f64>, &LayoutNode)> = rank
            .iter()
            .map(|id| by_id[id])
            .filter(|node| node.fixed.is_none())
            .map(|node| {
                let centres = above.get(&node.id).into_iter().flatten();
                let centres = centres.map(|from| placed[from].x + by_id[from].size.x / 2.0);
                let wanted = median(centres.collect()).map(|centre| centre - node.size.x / 2.0);
                (wanted, node)
            })
            .collect();
        order.sort_by(|a, b| {
            let key = |wanted: Option<f64>| wanted.unwrap_or(f64::INFINITY);
            key(a.0).total_cmp(&key(b.0)).then(a.1.id.cmp(&b.1.id))
        });
        let mut free = 0.0_f64;
        for (index, (wanted, node)) in order.into_iter().enumerate() {
            let mut x = match wanted {
                Some(wanted) if index == 0 => wanted,
                Some(wanted) => wanted.max(free),
                None => free,
            };
            while let Some(right) = nodes.iter().find_map(|other| {
                let at = other.fixed?;
                let right = at.x + other.width() + COLUMN_GAP;
                let beside = x < right && at.x < x + node.width() + COLUMN_GAP;
                let level = y < at.y + other.size.y && at.y < y + node.size.y;
                (beside && level).then_some(right)
            }) {
                x = right;
            }
            placed.insert(node.id, DVec2::new(x, y));
            free = x + node.width() + COLUMN_GAP;
        }
        y += height + RANK_GAP;
    }
    placed
}

/// The nodes by rank, topmost first. The rank of a node is the number of wires of the longest
/// path that ends at it.
fn ranks(
    by_id: &BTreeMap<ObjectId, &LayoutNode>,
    above: &BTreeMap<ObjectId, BTreeSet<ObjectId>>,
) -> Vec<Vec<ObjectId>> {
    let mut rank: BTreeMap<ObjectId, usize> = BTreeMap::new();
    let mut ranks: Vec<Vec<ObjectId>> = Vec::new();
    let mut waiting: Vec<ObjectId> = by_id.keys().copied().collect();
    while !waiting.is_empty() {
        waiting.retain(|&id| {
            let mut from = above.get(&id).into_iter().flatten();
            let Some(depth) = from.try_fold(0, |depth: usize, from| {
                rank.get(from).map(|&above| depth.max(above + 1))
            }) else {
                return true;
            };
            rank.insert(id, depth);
            if ranks.len() <= depth {
                ranks.resize(depth + 1, Vec::new());
            }
            ranks[depth].push(id);
            false
        });
    }
    ranks
}

/// The median of `values`, the mean of the middle two for an even number, or `None` for none.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let upper = *values.get(values.len() / 2)?;
    let lower = values[(values.len() - 1) / 2];
    Some(f64::midpoint(lower, upper))
}
