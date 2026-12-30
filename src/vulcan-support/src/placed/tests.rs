// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for what stands beside a model.

use std::sync::Arc;

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext, TaskEnd};

use super::*;
use crate::branch::{Grown, grow};
use crate::column::SupportPoint;
use crate::fixtures::block;
use crate::groups::{Group, Shape, SupportType};
use crate::profile::{Profiles, SupportProfile};
use crate::set::{Base, Braces, Raft};

/// Runs `work` on a worker.
fn on_worker<T: Send + 'static>(work: impl FnOnce(&TaskContext) -> T + Send + 'static) -> T {
    let pool = Pool::new(PoolConfig {
        workers: 3,
        screen_workers: 0,
    });
    match pool.submit(Queue::Background, "test", work).wait() {
        TaskEnd::Done(done) => done,
        _ => panic!("the work did not finish"),
    }
}

/// The distance the support type keeps, mm.
const DISTANCE_MM: f32 = 0.6;

/// A tree grown to a contact at the middle of the underside of a plate 30 mm up, with `wall`
/// beside the plate's supports.
fn grown(wall: Option<Mesh>) -> Grown {
    on_worker(move |task| {
        let base = Base {
            lift_mm: 5.0,
            raft: Raft::None,
            braces: Braces::None,
            on_model: true,
        };
        let group = Group {
            size: SupportType {
                name: "Heavy".to_owned(),
                tip_mm: 0.45,
                tip_depth_mm: 0.07,
                head_mm: 2.0,
                trunk_mm: 1.2,
                foot_mm: 6.0,
                foot_height_mm: 0.8,
                widest_trunk_mm: 3.0,
                most_tips: 6,
                distance_mm: DISTANCE_MM,
                steepest_lean_deg: 45.0,
                small_pillars: true,
                tines: true,
                gap_mm: 0.6,
                tine_distance_mm: 4.0,
            },
            shape: Shape::Tree,
            lean_deg: 45.0,
            spacing_mm: 4.0,
        };
        let sizes = [SupportProfile::of(&group, &base)];
        let mesh = block([-20.0, -20.0, 30.0], [20.0, 20.0, 32.0]);
        let tree = SurfaceTree::new(&mesh, task).expect("not cancelled");
        let model = ModelParts {
            parts: vec![(Arc::new(mesh), Arc::new(tree), DAffine3::IDENTITY, true)],
            frame: DAffine3::IDENTITY,
        };
        let clearances = Clearances::default();
        let walls = wall.map(|wall| Obstacle::new(wall, task).expect("not cancelled"));
        let mut placed = Placed::new(&model, &clearances);
        if let Some(walls) = &walls {
            placed = placed.beside(walls);
        }
        let point = [SupportPoint {
            contact: Vec3::new(0.0, 0.0, 30.0),
            group: 0,
        }];
        let profiles = Profiles::new(&sizes).expect("one group");
        grow(&point, &[], &placed, profiles, task).expect("not cancelled")
    })
}

#[test]
fn a_trunk_keeps_its_distance_from_a_wall() {
    let alone = grown(None);
    let [tree] = &alone.trees[..] else {
        panic!("one tree, not {}", alone.trees.len());
    };
    assert_eq!(tree.landing().base, Vec3::ZERO);

    let face_x = 0.5;
    let made = grown(Some(block([face_x, -10.0, 0.0], [1.5, 10.0, 20.0])));
    let [tree] = &made.trees[..] else {
        panic!("one tree, not {}", made.trees.len());
    };
    let landing = tree.landing();
    let root = tree.root();
    let off_mm = face_x - landing.base.x;
    assert!(off_mm - root.radius_mm >= DISTANCE_MM, "{landing:?}");
    // The foot is cut back towards the wall to just that distance.
    let cut = landing.pad_cut.expect("the foot is beside the wall");
    assert!(
        (cut.reach_mm[0] - (off_mm - DISTANCE_MM)).abs() < 1e-3,
        "{cut:?}"
    );
}

#[test]
fn nothing_lands_on_a_wall() {
    let made = grown(Some(block([-10.0, -1.0, 0.0], [10.0, 1.0, 20.0])));
    let [tree] = &made.trees[..] else {
        panic!("one tree, not {}", made.trees.len());
    };
    let landing = tree.landing();
    assert!(!landing.on_model && landing.base.z == 0.0, "{landing:?}");
    assert!(landing.base.y.abs() > 1.0 + DISTANCE_MM, "{landing:?}");
}
