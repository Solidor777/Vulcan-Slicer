// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::Supports;
use vulcan_support::{Base, Braces, Raft, SupportSet};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

#[test]
fn repair_after_supports_leaves_them_alone() {
    let corners = vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
    let faces = vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
    let body = |mesh, role| Body {
        mesh: Arc::new(mesh),
        placement: DAffine3::IDENTITY,
        role,
        skin: None,
    };
    let part = body(Mesh::new(corners.clone(), faces), BodyRole::Part);
    // One open triangle: a repair would refuse or change it.
    let support = body(Mesh::new(corners, vec![[0, 1, 2]]), BodyRole::Support);
    let set = Arc::new(SupportSet {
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
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
    });
    let input = Arc::new(Bodies {
        bodies: vec![part, support.clone()],
        spare: Vec::new(),
        supports: Some(Supports {
            set,
            placement: DAffine3::IDENTITY,
        }),
        frame: DAffine3::IDENTITY,
    });
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let given = Arc::clone(&input);
    let task = pool.submit(Queue::Background, "test.repair", move |context| {
        mend(&given, &ParamValues::new(), context)
    });
    let TaskEnd::Done(Ok(output)) = task.wait() else {
        panic!("the repair gives a result");
    };
    assert_eq!(output.bodies.bodies[1], support);
    assert!(Arc::ptr_eq(&output.bodies.bodies[1].mesh, &support.mesh));
    assert_eq!(output.bodies.supports, input.supports);
    assert_eq!(output.facts, "Nothing to repair");
}
