// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for picking supports.

use glam::{Vec2, Vec3};

use super::*;
use crate::groups::{Group, Shape, SupportType};
use crate::set::{Base, Braces, Raft};
use crate::tree::{Landing, TreeNode};

/// A lone trunk at `y`, 20 mm tall.
fn trunk(point: usize, y: f32) -> SupportTree {
    let node = |z, parent, point| TreeNode {
        position: Vec3::new(0.0, y, z),
        radius_mm: 0.5,
        parent,
        point,
        head: None,
    };
    let landing = Landing {
        base: Vec3::new(0.0, y, 0.0),
        on_model: false,
        pad_offset: Vec2::ZERO,
        pad_cut: None,
        on_support: false,
        in_plate: false,
    };
    let nodes = vec![node(20.0, Some(1), Some(point)), node(18.0, None, None)];
    SupportTree::new(nodes, 1, landing)
}

#[test]
fn picking_takes_the_nearer_of_two_trunks() {
    let size = SupportType {
        name: "Medium".to_owned(),
        tip_mm: 0.35,
        tip_depth_mm: 0.07,
        head_mm: 2.0,
        trunk_mm: 1.0,
        foot_mm: 6.0,
        foot_height_mm: 0.8,
        widest_trunk_mm: 3.0,
        most_tips: 6,
        distance_mm: 0.6,
        steepest_lean_deg: 45.0,
        small_pillars: true,
    };
    let set = SupportSet {
        base: Base {
            lift_mm: 5.0,
            raft: Raft::None,
            braces: Braces::None,
            on_model: true,
        },
        passes: 1,
        types: Vec::new(),
        groups: vec![Group {
            size,
            shape: Shape::Vertical,
            lean_deg: 45.0,
            spacing_mm: 4.0,
        }],
        tips: Vec::new(),
        // The nearer one comes second, so that the order of the trees does not pick it.
        trees: vec![trunk(0, 10.0), trunk(1, 0.0)],
        braces: Vec::new(),
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
    };

    let hit = grab(&set, Vec3::new(0.0, -50.0, 9.0), Vec3::Y, |_| 0.2, |_| -1.0).expect("a hit");

    assert_eq!((hit.tree, hit.part), (1, Part::Trunk));
}
