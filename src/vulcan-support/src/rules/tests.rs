// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for running rules.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Mesh, MeshHash};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::groups::{Shape, SupportType};
use crate::mesher;
use crate::set::{Base, Braces, Raft};

mod shapes;
use shapes::{add_box, add_pin};

/// A table of 40 x 40 x 3 mm, its underside 10 mm up, on one leg.
fn table() -> Mesh {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [40.0, 40.0, 13.0], false);
    add_box(&mut mesh, [17.0, 17.0, 0.0], [23.0, 23.0, 10.5], false);
    mesh
}

fn size(name: &str, tip_mm: f32, trunk_mm: f32, foot_mm: f32) -> SupportType {
    SupportType {
        name: name.to_owned(),
        tip_mm,
        tip_depth_mm: 0.07,
        head_mm: 2.0,
        trunk_mm,
        foot_mm,
        foot_height_mm: 0.8,
        widest_trunk_mm: 3.0,
        most_tips: 6,
        distance_mm: 0.6,
        steepest_lean_deg: 45.0,
        small_pillars: true,
    }
}

fn heavy() -> SupportType {
    size("Heavy", 0.45, 1.2, 8.0)
}

fn medium() -> SupportType {
    size("Medium", 0.35, 1.0, 6.0)
}

fn light() -> SupportType {
    size("Light", 0.25, 0.8, 4.0)
}

fn rule(number: u32, place: Where, size: SupportType, shape: Shape, spacing_mm: f32) -> Rule {
    Rule {
        number,
        place,
        height_mm: [0.0, f32::INFINITY],
        area_mm2: [0.0, f32::INFINITY],
        group: Group {
            size,
            shape,
            lean_deg: 45.0,
            spacing_mm,
        },
        join: true,
    }
}

const OVERHANGS: Where = Where::Overhangs {
    from_deg: 45.0,
    to_deg: 90.0,
};

/// What `rules` give under `mesh` raised 5 mm, and the hash of its mesh, on `workers` workers.
fn supports(mesh: Mesh, rules: Vec<Rule>, workers: usize) -> (SupportSet, MeshHash) {
    let pool = Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "rules", move |context| {
        let mesh = Arc::new(mesh);
        let tree = Arc::new(SurfaceTree::new(&mesh, context)?);
        let lift = DAffine3::from_translation(DVec3::new(0.0, 0.0, 5.0));
        let model = ModelParts {
            parts: vec![(mesh, tree, lift, true)],
            frame: lift,
        };
        let start = SupportSet {
            base: Base {
                lift_mm: 5.0,
                raft: Raft::Plate { thickness_mm: 1.0 },
                braces: Braces::Zigzag { from_mm: 15.0 },
                on_model: true,
            },
            passes: 0,
            types: Vec::new(),
            groups: Vec::new(),
            tips: Vec::new(),
            trees: Vec::new(),
            braces: Vec::new(),
            rules: Vec::new(),
            edits: Vec::new(),
            tree_ends: Vec::new(),
        };
        let surfaced = [Surfaced::default()];
        let mut set = run(&model, &surfaced, &rules, start, 0.05, context)?;
        let clearances = Clearances::default();
        let meshed = mesher::mesh(&mut set, &Placed::new(&model, &clearances), context)?;
        Ok::<_, Cancelled>((set, meshed.hash()))
    });
    let TaskEnd::Done(Ok(made)) = task.wait() else {
        panic!("the rules were neither cancelled nor broken");
    };
    made
}

#[test]
fn a_second_rule_over_the_same_spots_adds_none() {
    let over = |number| rule(number, OVERHANGS, medium(), Shape::Tree, 4.0);
    let (set, _) = supports(table(), vec![over(1), over(2)], 2);
    assert!(set.rules[0].tips > 0);
    assert_eq!(set.rules[1].tips, 0);
    assert_eq!(set.tips.len(), set.rules[0].tips as usize);
}

#[test]
fn the_first_rule_gives_the_type() {
    for [first, second] in [[heavy(), light()], [light(), heavy()]] {
        let over = |number, size| rule(number, OVERHANGS, size, Shape::Tree, 4.0);
        let name = first.name.clone();
        let (set, _) = supports(table(), vec![over(1, first), over(2, second)], 2);
        assert!(!set.tips.is_empty());
        for tree in &set.trees {
            for (node, at) in tree.nodes().iter().enumerate() {
                if at.point.is_some() {
                    let group = &set.groups[usize::from(tree.head_group(node))];
                    assert_eq!(group.size.name, name);
                }
            }
        }
    }
}

#[test]
fn an_island_beside_a_support_still_gets_its_own() {
    let pins = [Vec3::new(5.0, 5.0, 8.0), Vec3::new(6.0, 5.0, 8.5)];
    let mut mesh = table();
    for point in pins {
        add_pin(&mut mesh, point, 0.4, 10.5 - point.z);
    }
    // Only the first pin is as low as the first rule looks.
    let lowest = Rule {
        height_mm: [0.0, 8.2],
        ..rule(1, Where::Lowest, heavy(), Shape::Vertical, 4.0)
    };
    let islands = rule(2, Where::Islands, medium(), Shape::Tree, 4.0);
    let (set, _) = supports(mesh, vec![lowest, islands], 2);
    for point in pins {
        let held = set
            .tips
            .iter()
            .any(|tip| tip.spot.at.distance(point.as_dvec3()) < 0.3);
        assert!(held, "no tip at {point}");
    }
}

#[test]
fn the_same_bytes_with_one_worker_and_eight() {
    let edges = Where::Edges {
        overhangs: true,
        islands: false,
        from_deg: 45.0,
        to_deg: 90.0,
    };
    let rules = || {
        let mut over_1_mm2 = rule(2, Where::Islands, medium(), Shape::Tree, 4.0);
        over_1_mm2.area_mm2 = [1.0, f32::INFINITY];
        vec![
            rule(1, Where::Lowest, heavy(), Shape::Vertical, 4.0),
            over_1_mm2,
            rule(3, OVERHANGS, medium(), Shape::Tree, 4.0),
            rule(4, edges, light(), Shape::Tree, 3.0),
            rule(5, Where::Islands, light(), Shape::Tree, 4.0),
        ]
    };
    let one = supports(table(), rules(), 1);
    let eight = supports(table(), rules(), 8);
    assert!(!one.0.trees.is_empty());
    assert_eq!(one, eight);
}

#[test]
fn a_support_on_a_sharp_point_holds_its_island() {
    // A pin that hangs straight down, and one whose point reaches out to the side.
    let points = [Vec3::new(5.0, 5.0, 8.0), Vec3::new(15.0, 5.0, 8.0)];
    for (point, out_mm) in points.into_iter().zip([0.0, 2.0]) {
        let mut mesh = Mesh::default();
        add_pin(&mut mesh, point, 0.4, 2.5);
        mesh.vertices[0].x -= out_mm;
        let rules = vec![
            rule(1, Where::Lowest, heavy(), Shape::Vertical, 4.0),
            rule(2, Where::Islands, light(), Shape::Tree, 4.0),
        ];
        let (set, _) = supports(mesh, rules, 2);
        let tips: Vec<u32> = set.rules.iter().map(|rule| rule.tips).collect();
        assert_eq!(tips, [1, 0], "a point {out_mm} mm out");
        assert!(set.rules.iter().all(|rule| rule.unreached.is_empty()));
    }
}

#[test]
fn a_wide_island_is_held_all_over_after_one_support() {
    // A level underside with one corner a little lower than the rest.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [20.0, 20.0, 12.0], false);
    mesh.vertices[0].z -= 0.01;
    let rules = vec![
        rule(1, Where::Lowest, heavy(), Shape::Vertical, 4.0),
        rule(2, Where::Islands, medium(), Shape::Tree, 4.0),
    ];
    let (set, _) = supports(mesh, rules, 2);
    assert_eq!(set.rules[0].tips, 1);
    assert!(set.rules[1].tips > 15, "{}", set.rules[1].tips);
    // The far corner is held, and the one with a support gets no second.
    let tips_near = |x: f64, y: f64, within_mm: f64| {
        set.tips
            .iter()
            .filter(|tip| tip.spot.at.truncate().distance(glam::DVec2::new(x, y)) < within_mm)
            .count()
    };
    assert!(tips_near(20.0, 20.0, 1.0) > 0);
    assert_eq!(tips_near(0.0, 0.0, 2.0), 1);
}

#[test]
fn a_spot_without_room_is_listed_beside_a_support_on_its_island() {
    // A floating strip over a block that leaves no room under its right half.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [20.0, 2.0, 11.0], false);
    add_box(&mut mesh, [8.0, -1.0, 0.0], [21.0, 3.0, 9.9], false);
    let rules = vec![rule(1, Where::Islands, medium(), Shape::Tree, 4.0)];
    let (set, _) = supports(mesh, rules, 2);
    assert!(set.rules[0].tips > 0);
    let unreached = &set.rules[0].unreached;
    assert!(
        unreached.iter().any(|spot| spot.spot.at.x > 17.0),
        "{unreached:?}"
    );
}

#[test]
fn a_spot_without_room_leaves_its_neighbours_to_be_tried() {
    // Two small ledges on a wall. Under the lower one a block leaves no room.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 0.0], [5.0, 4.5, 20.0], false);
    add_box(&mut mesh, [4.9, 0.0, 10.0], [6.5, 2.0, 11.0], false);
    add_box(&mut mesh, [4.9, 0.0, 0.0], [8.0, 2.0, 9.9], false);
    add_box(&mut mesh, [4.9, 2.5, 10.5], [6.5, 4.5, 11.5], false);
    let rules = vec![rule(1, OVERHANGS, medium(), Shape::Tree, 4.0)];
    let (set, _) = supports(mesh, rules, 2);
    assert!(
        set.tips.iter().any(|tip| tip.spot.at.y > 2.4),
        "{:?}",
        set.rules
    );
}
