// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec3, Vec3};
use vulcan_geom::Spot;

use super::*;
use crate::{Landing, Shape, TreeNode};

fn group(name: &str) -> Group {
    Group {
        size: SupportType {
            name: name.to_owned(),
            tip_mm: 0.4,
            tip_depth_mm: 0.2,
            head_mm: 2.0,
            trunk_mm: 1.0,
            foot_mm: 6.0,
            foot_height_mm: 0.8,
            widest_trunk_mm: 2.0,
            most_tips: 8,
            distance_mm: 0.6,
            steepest_lean_deg: 45.0,
            small_pillars: true,
            tines: true,
            gap_mm: 0.6,
            tine_distance_mm: 4.0,
        },
        shape: Shape::Tree,
        lean_deg: 45.0,
        spacing_mm: 4.0,
    }
}

fn tip(x: f64) -> Tip {
    Tip {
        spot: Spot {
            at: DVec3::new(x, 0.0, 10.0),
            facing: DVec3::NEG_Z,
            origin: 0,
        },
        maker: Maker::Rule { pass: 0, rule: 1 },
        island: false,
    }
}

fn node(x: f32, parent: Option<usize>, point: Option<usize>) -> TreeNode {
    TreeNode {
        position: Vec3::new(x, 0.0, if point.is_some() { 10.0 } else { 5.0 }),
        radius_mm: 0.5,
        parent,
        point,
        head: None,
    }
}

/// A trunk that carries the tips `first` and `first + 1`.
fn tree(first: usize) -> SupportTree {
    let x = first as f32;
    let nodes = vec![
        node(x, None, None),
        node(x, Some(0), Some(first)),
        node(x + 1.0, Some(0), Some(first + 1)),
    ];
    SupportTree::new(nodes, 0, Landing::on_part(Vec3::new(x, 0.0, 0.0)))
}

fn set(trees: usize) -> SupportSet {
    SupportSet {
        base: Base {
            lift_mm: 5.0,
            raft: Raft::Plate { thickness_mm: 1.0 },
            braces: Braces::Zigzag { from_mm: 15.0 },
            on_model: true,
        },
        passes: 1,
        types: vec![group("Medium").size],
        groups: vec![group("Medium")],
        tips: (0..2 * trees).map(|at| tip(at as f64)).collect(),
        trees: (0..trees).map(|at| tree(2 * at)).collect(),
        braces: Vec::new(),
        fins: Vec::new(),
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
        fin_ends: Vec::new(),
    }
}

#[test]
fn a_set_reads_back_from_its_json() {
    let mut written = set(2);
    written.groups.push(group("Heavy"));
    written.trees[1].set_group(1);
    written.braces.push(HandBrace {
        first: 0,
        second: 2,
    });
    written.rules.push(RuleResult {
        rule: 1,
        tips: 4,
        unreached: vec![Unreached {
            spot: tip(9.0).spot,
            why: NoStand::NoRoom,
        }],
        fins: 0,
        fin_layer_mm2: 0.0,
    });
    let json = serde_json::to_string(&written).expect("a set writes");
    let read: SupportSet = serde_json::from_str(&json).expect("the set reads");
    assert_eq!(read, written);
}

#[test]
fn a_saved_tip_without_an_island_mark_counts_as_holding_one() {
    let mut saved = serde_json::to_value(tip(1.0)).unwrap();
    saved.as_object_mut().unwrap().remove("island").unwrap();

    let read: Tip = serde_json::from_value(saved).unwrap();

    assert!(read.island);
}

#[test]
fn dropping_a_tree_renumbers_its_tips() {
    let mut supports = set(3);
    supports.trees.remove(1);
    let held = |supports: &SupportSet| -> Vec<Tip> {
        let points = supports.trees.iter().flat_map(SupportTree::points);
        points.map(|point| supports.tips[point]).collect()
    };
    let before = held(&supports);

    supports.drop_unused();

    assert_eq!(supports.tips.len(), 4);
    assert_eq!(held(&supports), before);
}
