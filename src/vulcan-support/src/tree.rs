// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The trees that carry tips down, where each comes to rest and how its pad is cut.

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::groups::SupportType;
use crate::set::Raft;

/// One joint of a support, hanging from the node below it, so the parent link points down and the
/// root is at the bottom. Positions are in the coordinates of the description: the plate's
/// directions, millimetres, height from the plate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    /// Where the joint is, mm.
    pub position: Vec3,
    /// Radius of the strut arriving here, millimetres.
    pub radius_mm: f32,
    /// The node underneath, or `None` at the root.
    pub parent: Option<usize>,
    /// Index into the tips of the [`crate::SupportSet`] when this node is one of them.
    pub point: Option<usize>,
    /// The group this tip's head is built to when it is not the tree's own: a tip merged
    /// into the trunk of a group with a heavier head keeps its own.
    pub head: Option<u16>,
}

impl TreeNode {
    /// Whether the node is a tip.
    pub fn is_leaf(&self) -> bool {
        self.point.is_some()
    }
}

/// One support: the tips it holds, the struts carrying them down and where the trunk rests.
/// Without branching it is a tree of one node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupportTree {
    nodes: Vec<TreeNode>,
    root: usize,
    landing: Landing,
    /// Index into the groups of the [`crate::SupportSet`] this tree is built to.
    group: u16,
}

impl SupportTree {
    /// `root` indexes `nodes`, and every other node reaches it through its parents.
    pub fn new(nodes: Vec<TreeNode>, root: usize, landing: Landing) -> Self {
        Self {
            nodes,
            root,
            landing,
            group: 0,
        }
    }

    /// Builds the whole tree to `group`, every head of it included.
    pub fn set_group(&mut self, group: u16) {
        self.group = group;
        for node in &mut self.nodes {
            node.head = None;
        }
    }

    /// Builds the trunk to `group` and leaves each head to the group it names, forgetting
    /// the names that are now the tree's own.
    pub fn settle(&mut self, group: u16) {
        self.group = group;
        for node in &mut self.nodes {
            node.head = node.head.filter(|head| *head != group);
        }
    }

    /// Which group the tree is built to: its trunk, its foot and every head
    /// that names no other.
    pub fn group(&self) -> u16 {
        self.group
    }

    /// Which group the head on `node` is built to.
    pub fn head_group(&self, node: usize) -> u16 {
        self.nodes
            .get(node)
            .and_then(|node| node.head)
            .unwrap_or(self.group)
    }

    /// The group of every tip the tree carries, in the order its nodes are stored.
    pub fn tip_groups(&self) -> impl Iterator<Item = u16> + '_ {
        self.nodes
            .iter()
            .filter(|node| node.is_leaf())
            .map(|node| node.head.unwrap_or(self.group))
    }

    /// The tree without the tips built to `group`, or `None` when its trunk is that
    /// group's or nothing is left to hold.
    #[must_use]
    pub fn without_group(&self, group: u16) -> Option<Self> {
        if self.group == group {
            return None;
        }
        let cut: Vec<usize> = (0..self.nodes.len())
            .filter(|node| self.nodes[*node].is_leaf() && self.head_group(*node) == group)
            .collect();
        self.without(&cut)
    }

    /// Bends the tree onto a knee: a new root at `position` that the old one hangs from,
    /// for a support that had to lean before it found room to stand.
    pub fn stand_on_knee(&mut self, position: Vec3, radius_mm: f32) {
        self.bend_under(self.root, position, radius_mm);
    }

    /// Bends the strut under `node` at a new joint at `position`, which hangs from what
    /// `node` hung from; under the root, the joint becomes the root.
    pub fn bend_under(&mut self, node: usize, position: Vec3, radius_mm: f32) {
        let knee = self.nodes.len();
        self.nodes.push(TreeNode {
            position,
            radius_mm,
            parent: self.nodes[node].parent,
            point: None,
            head: None,
        });
        self.nodes[node].parent = Some(knee);
        if node == self.root {
            self.root = knee;
        }
    }

    /// Bends the tree onto a knee at `position` and stands it on `landing` from there.
    pub fn lean_to(&mut self, position: Vec3, radius_mm: f32, landing: Landing) {
        self.stand_on_knee(position, radius_mm);
        self.landing = landing;
    }

    /// Every joint of the tree.
    pub fn nodes(&self) -> &[TreeNode] {
        &self.nodes
    }

    /// The node the trunk descends from, the one every other node hangs off.
    pub fn root(&self) -> &TreeNode {
        &self.nodes[self.root]
    }

    /// Index of the root among the nodes.
    pub fn root_index(&self) -> usize {
        self.root
    }

    /// Where the trunk under the root comes to rest.
    pub fn landing(&self) -> Landing {
        self.landing
    }

    /// The support points this tree holds up, in the order its nodes are stored.
    pub fn points(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes.iter().filter_map(|node| node.point)
    }

    /// Renumbers the points this tree holds as the points list reads once `taken`, sorted,
    /// have gone from it.
    pub(crate) fn close_up_points(&mut self, taken: &[usize]) {
        for point in self.nodes.iter_mut().filter_map(|node| node.point.as_mut()) {
            *point -= taken.partition_point(|before| *before < *point);
        }
    }

    /// Renumbers the groups this tree is built to as the list of groups reads once `taken`,
    /// sorted and holding none of them, have gone from it.
    pub(crate) fn close_up_groups(&mut self, taken: &[u16]) {
        let heads = self.nodes.iter_mut().filter_map(|node| node.head.as_mut());
        for group in std::iter::once(&mut self.group).chain(heads) {
            *group -= taken.partition_point(|before| before < group) as u16;
        }
    }

    /// How many tips the tree carries. One for a plain vertical column.
    pub fn tip_count(&self) -> usize {
        self.nodes.iter().filter(|node| node.is_leaf()).count()
    }

    /// The same tree with every position put through `matrix`, between the coordinates of the
    /// description and others; radii are left alone so a support keeps its thickness when the
    /// model is scaled.
    #[must_use]
    pub fn moved(&self, matrix: Mat4) -> Self {
        let mut moved = self.clone();
        for node in &mut moved.nodes {
            node.position = matrix.transform_point3(node.position);
        }
        moved.landing.base = matrix.transform_point3(moved.landing.base);
        moved.landing.pad_offset = matrix
            .transform_vector3(moved.landing.pad_offset.extend(0.0))
            .truncate();
        moved.landing.pad_cut = moved.landing.pad_cut.map(|cut| cut.moved(matrix));
        moved
    }

    /// Carries one node to `to`, which moves the struts meeting there with it: this is
    /// what bends a joint rather than lengthening a strut.
    pub fn move_node(&mut self, node: usize, to: Vec3) {
        if let Some(node) = self.nodes.get_mut(node) {
            node.position = to;
        }
    }

    /// Puts the foot at `base`, which always stands on the plate once a hand has aimed it.
    pub fn move_landing(&mut self, base: Vec3) {
        self.landing = Landing {
            base,
            on_model: false,
            pad_offset: Vec2::ZERO,
            pad_cut: None,
            on_support: false,
            in_plate: false,
        };
    }

    /// Builds every strut of the tree `radius_mm` wide, for one that is to be as thin as
    /// a small pillar all the way up.
    pub fn set_radius_mm(&mut self, radius_mm: f32) {
        for node in &mut self.nodes {
            node.radius_mm = radius_mm;
        }
    }

    /// Stands the tree on `landing`, for a trunk a hand has carried somewhere a column
    /// was dropped from again.
    pub fn stand_on(&mut self, landing: Landing) {
        self.landing = landing;
    }

    /// The tree without the nodes in `cut` and everything they hold up, or `None` when nothing is
    /// left to hold: the root went or every tip did; a joint left with nothing above goes too.
    #[must_use]
    pub fn without(&self, cut: &[usize]) -> Option<Self> {
        let mut kept: Vec<bool> = (0..self.nodes.len())
            .map(|node| !self.hangs_from(node, cut))
            .collect();
        loop {
            let mut holds = vec![false; self.nodes.len()];
            for (node, _) in self
                .nodes
                .iter()
                .enumerate()
                .filter(|(node, _)| kept[*node])
            {
                if let Some(parent) = self.nodes[node].parent {
                    holds[parent] = true;
                }
            }
            let bare: Vec<usize> = (0..self.nodes.len())
                .filter(|node| kept[*node] && !self.nodes[*node].is_leaf() && !holds[*node])
                .collect();
            if bare.is_empty() {
                break;
            }
            for node in bare {
                kept[node] = false;
            }
        }
        if !kept[self.root] {
            return None;
        }

        let mut renumbered = vec![0usize; self.nodes.len()];
        let mut next = 0;
        for (node, kept) in kept.iter().enumerate() {
            renumbered[node] = next;
            next += usize::from(*kept);
        }
        let nodes = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(node, _)| kept[*node])
            .map(|(_, node)| TreeNode {
                parent: node.parent.map(|parent| renumbered[parent]),
                ..*node
            })
            .collect();
        Some(Self {
            nodes,
            root: renumbered[self.root],
            ..self.clone()
        })
    }

    /// Whether `node` is one of `cut` or hangs, through its parents, from one of them.
    fn hangs_from(&self, node: usize, cut: &[usize]) -> bool {
        let mut at = Some(node);
        // No longer than the tree is deep; the count guards a file with a loop in it.
        for _ in 0..=self.nodes.len() {
            let Some(here) = at else {
                return false;
            };
            if cut.contains(&here) {
                return true;
            }
            at = self.nodes.get(here).and_then(|node| node.parent);
        }
        false
    }

    /// Where the tree touches the model: the position of every tip it carries.
    pub fn contacts(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.nodes
            .iter()
            .filter(|node| node.is_leaf())
            .map(|node| node.position)
    }

    /// Every strut, as the pair of nodes it runs between, child first.
    pub fn struts(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(child, node)| node.parent.map(|parent| (child, parent)))
    }
}

/// Where a column dropped straight down from its contact comes to rest.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Landing {
    /// The resting point, mm.
    pub base: Vec3,
    /// It landed on the model rather than on the plate, so it needs no foot.
    pub on_model: bool,
    /// How far the middle of the pad stands off `base` across the plate, mm; zero puts it under
    /// the trunk.
    pub pad_offset: Vec2,
    /// The pad cut back where the model stands beside it, or `None` for a whole one.
    pub pad_cut: Option<PadCut>,
    /// Landed on the trunk of a thicker support of another group at `base`; `on_model` is set with
    /// it and no foot is needed.
    pub on_support: bool,
    /// The head runs straight into the plate at `base`, no foot under it: the part is lower than
    /// a pad and the shortest pillar.
    pub in_plate: bool,
}

impl Landing {
    /// A landing on the part at `base`, which needs no foot.
    pub fn on_part(base: Vec3) -> Self {
        Self {
            base,
            on_model: true,
            pad_offset: Vec2::ZERO,
            pad_cut: None,
            on_support: false,
            in_plate: false,
        }
    }

    /// Height at which the pillar body ends, mm: the top of the foot or the raft, or the depth
    /// it sinks into what it stands on.
    pub fn pillar_bottom_z(&self, size: &SupportType, raft: Raft) -> f32 {
        if self.on_support || self.in_plate {
            // On the axis of the trunk it joins, which is already inside that trunk.
            self.base.z
        } else if self.on_model {
            // Sunk into what it stands on, so the two cure as one solid.
            self.base.z - size.tip_depth_mm
        } else {
            // A raft takes the place of the foot.
            let footing_mm = match raft {
                Raft::None => size.foot_height_mm,
                Raft::Plate { thickness_mm } | Raft::Strips { thickness_mm } => thickness_mm,
            };
            self.base.z + footing_mm
        }
    }

    /// The middle of the pad on the plate, mm.
    pub fn pad_centre(&self) -> Vec3 {
        self.base + self.pad_offset.extend(0.0)
    }

    /// Height of the lowest point of the whole column, mm.
    pub fn bottom_z(&self, size: &SupportType, raft: Raft) -> f32 {
        if self.on_model {
            self.pillar_bottom_z(size, raft)
        } else {
            self.base.z
        }
    }
}

/// How many ways round its middle a pad is cut back by the model beside it.
pub const PAD_SECTORS: usize = 16;

/// A pad cut back where the model stands beside it: how far it reaches from its middle in each of
/// [`PAD_SECTORS`] directions, from +x counter-clockwise, mm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PadCut {
    /// The reach in each sector, mm.
    pub reach_mm: [f32; PAD_SECTORS],
}

impl PadCut {
    /// How far the pad reaches towards `angle`, radians from +x, between the two sectors
    /// either side of it, mm.
    pub fn reach_at(&self, angle: f32) -> f32 {
        let at = angle.rem_euclid(std::f32::consts::TAU) / sector_angle();
        let below = (at.floor() as usize) % PAD_SECTORS;
        let above = (below + 1) % PAD_SECTORS;
        let along = at.fract();
        self.reach_mm[below] * (1.0 - along) + self.reach_mm[above] * along
    }

    /// The same cut with the plate turned `angle` radians about the pad's middle.
    #[must_use]
    pub fn turned(&self, angle: f32) -> Self {
        Self {
            reach_mm: std::array::from_fn(|sector| {
                self.reach_at(sector as f32 * sector_angle() - angle)
            }),
        }
    }

    /// The same cut carried through `matrix`: turned with it, its reach left alone as a
    /// pad's width is.
    #[must_use]
    pub fn moved(&self, matrix: Mat4) -> Self {
        let x = matrix.transform_vector3(Vec3::X);
        self.turned(x.y.atan2(x.x))
    }

    /// `point` of a pad standing at `centre`, pulled in across the plate to the cut.
    pub fn pull_in(&self, centre: Vec3, point: Vec3) -> Vec3 {
        let out = (point - centre).truncate();
        let reach_mm = self.reach_at(out.y.atan2(out.x));
        if out.length() <= reach_mm {
            return point;
        }
        (centre.truncate() + out.normalize() * reach_mm).extend(point.z)
    }
}

fn sector_angle() -> f32 {
    std::f32::consts::TAU / PAD_SECTORS as f32
}
