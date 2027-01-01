// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for changing supports by hand.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec2, Vec3};
use vulcan_geom::Spot;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext, TaskEnd};

use super::*;
use crate::column::MAX_LEAN_PER_DROP;
use crate::fixtures::block;
use crate::groups::Shape;
use crate::placed::Clearances;
use crate::set::{Base, Braces, Maker, Raft, Tip};

fn group(tip_mm: f32, trunk_mm: f32) -> Group {
    Group {
        size: SupportType {
            name: format!("{trunk_mm}"),
            tip_mm,
            tip_depth_mm: 0.07,
            head_mm: 2.0,
            trunk_mm,
            foot_mm: 6.0,
            foot_height_mm: 0.8,
            widest_trunk_mm: 3.0,
            most_tips: 6,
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

/// Runs `work` on a worker, over a plate with its underside at 30 mm and a block up to 25 mm
/// beside the middle, with an empty set.
fn under_a_plate(work: impl FnOnce(Scene<'_, '_>, &TaskContext) + Send + 'static) {
    let pool = Pool::new(PoolConfig {
        workers: 3,
        screen_workers: 0,
    });
    let end = pool
        .submit(Queue::Background, "test", move |task| {
            let meshes = [
                block([-20.0, -20.0, 30.0], [20.0, 20.0, 32.0]),
                block([8.0, -3.0, 0.0], [12.0, 3.0, 25.0]),
            ];
            let parts = meshes
                .into_iter()
                .map(|mesh| {
                    let tree = SurfaceTree::new(&mesh, task).expect("not cancelled");
                    (Arc::new(mesh), Arc::new(tree), DAffine3::IDENTITY, true)
                })
                .collect();
            let model = ModelParts {
                parts,
                frame: DAffine3::IDENTITY,
            };
            let clearances = Clearances::default();
            let scene = Scene {
                model: &model,
                placed: &Placed::new(&model, &clearances),
                set: empty_set(),
            };
            work(scene, task);
        })
        .wait();
    assert!(matches!(end, TaskEnd::Done(())), "the work did not finish");
}

struct Scene<'a, 'b> {
    model: &'a ModelParts,
    placed: &'a Placed<'b>,
    set: SupportSet,
}

impl Scene<'_, '_> {
    /// Adds a tip under the plate at `x`.
    fn add(&mut self, x: f64, size: Group, task: &TaskContext) {
        let maker = Maker::Hand { pass: 0, edit: 0 };
        let spot = under(x, 0.0);
        add(
            &mut self.set,
            spot,
            size,
            maker,
            self.model,
            self.placed,
            task,
        )
        .expect("not cancelled")
        .expect("room for a support");
    }
}

fn empty_set() -> SupportSet {
    SupportSet {
        base: Base {
            lift_mm: 5.0,
            raft: Raft::None,
            braces: Braces::None,
            on_model: true,
        },
        passes: 1,
        types: Vec::new(),
        groups: Vec::new(),
        tips: Vec::new(),
        trees: Vec::new(),
        braces: Vec::new(),
        fins: Vec::new(),
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
        fin_ends: Vec::new(),
    }
}

/// The spot on the underside of the plate at `x`, `y`.
fn under(x: f64, y: f64) -> Spot {
    Spot {
        at: DVec3::new(x, y, 30.0),
        facing: -DVec3::Z,
        origin: 0,
    }
}

fn heavy() -> Group {
    group(0.45, 1.2)
}

fn light() -> Group {
    group(0.25, 0.8)
}

#[test]
fn a_moved_tip_keeps_its_foot() {
    under_a_plate(|mut scene, task| {
        scene.add(0.0, heavy(), task);
        let landing = scene.set.trees[0].landing();

        let to = under(0.0, 3.0);
        move_tip(&mut scene.set, 0, to, scene.model, scene.placed).expect("room to move");

        let tree = &scene.set.trees[0];
        assert_eq!(tree.landing(), landing);
        assert_eq!(tree.contacts().next(), Some(Vec3::new(0.0, 3.0, 30.0)));
        // Every strut under a head, and the trunk down to the foot.
        let nodes = tree.nodes();
        let struts = tree
            .struts()
            .filter(|(child, _)| !nodes[*child].is_leaf())
            .map(|(child, parent)| nodes[child].position - nodes[parent].position);
        for run in struts.chain([tree.root().position - landing.base]) {
            assert!(
                run.truncate().length() <= run.z * MAX_LEAN_PER_DROP + 1e-3,
                "{run}"
            );
        }
    });
}

#[test]
fn a_foot_does_not_go_into_the_model() {
    under_a_plate(|mut scene, task| {
        scene.add(0.0, heavy(), task);
        let before = scene.set.clone();

        let into_the_block = Vec2::new(10.0, 0.0);
        let moved = move_foot(&mut scene.set, 0, into_the_block, scene.placed);

        assert_eq!(moved, Err(Refused::NoRoom));
        assert_eq!(scene.set, before);
    });
}

#[test]
fn removing_a_trunk_leaves_nothing_in_the_air() {
    under_a_plate(|mut scene, task| {
        scene.add(0.0, heavy(), task);
        scene.add(-4.0, light(), task);
        assert!(scene.set.trees[1].landing().on_support);

        let unreached = remove(&mut scene.set, &[0], scene.placed, task).expect("not cancelled");

        assert_eq!(unreached, []);
        let [tree] = &scene.set.trees[..] else {
            panic!("one tree, not {}", scene.set.trees.len());
        };
        let landing = tree.landing();
        assert!(!landing.on_support && !landing.on_model);
        assert_eq!(landing.base.z, 0.0);
    });
}

#[test]
fn a_tip_is_not_found_from_the_other_side() {
    let mut set = empty_set();
    // A tip on the underside of a wall 0.3 mm thick.
    set.tips.push(Tip {
        spot: under(0.0, 0.0),
        maker: Maker::Hand { pass: 0, edit: 0 },
        island: false,
    });
    let other_side = Spot {
        at: DVec3::new(0.0, 0.0, 30.3),
        facing: DVec3::Z,
        origin: 0,
    };

    assert_eq!(
        find_tip(&set, under(0.0, 0.0), &DAffine3::IDENTITY),
        Some((0, 0.0))
    );
    assert_eq!(find_tip(&set, other_side, &DAffine3::IDENTITY), None);
}

#[test]
fn a_tip_is_followed_to_a_rules_support_near_enough_and_no_other() {
    under_a_plate(|mut scene, task| {
        scene.add(0.0, heavy(), task);
        let follow = |set: &SupportSet, x: f64, chosen: &[Spot]| {
            follow_tip(set, under(x, 0.0), chosen, &DAffine3::IDENTITY).map(|(tip, _)| tip)
        };
        // A support made by hand is found only where it stands.
        assert_eq!(follow(&scene.set, 1.0, &[]), None);

        scene.set.tips[0].maker = Maker::Rule { pass: 0, rule: 1 };
        // Half the diagonal of a square of 4 mm is 2.83 mm.
        assert_eq!(follow(&scene.set, 2.8, &[]), Some(0));
        assert_eq!(follow(&scene.set, 2.9, &[]), None);
        assert_eq!(follow(&scene.set, 2.8, &[under(2.8, 0.0)]), None);
        // A rule's support that a hand moved to where it stands is left alone.
        assert_eq!(follow(&scene.set, 2.8, &[under(0.0, 0.0)]), None);
    });
}
