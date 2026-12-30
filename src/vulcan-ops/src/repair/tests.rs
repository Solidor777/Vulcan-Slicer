// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::Supports;
use vulcan_support::{Base, Braces, Raft, SupportSet};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::made::tests::{Rig, cuboid};
use vulcan_graph::scene::{HOLLOW, SKIN};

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
        fins: Vec::new(),
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
        fin_ends: Vec::new(),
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

#[test]
fn a_rebuilt_model_keeps_its_hollow() {
    let mut rig = Rig::new();
    let (cube, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(10.0)));
    let hollow = rig.step(cube, import, HOLLOW, &[]);
    let rebuild = rig.step(cube, hollow, REPAIR, &[("rebuild", Value::Bool(true))]);
    let bodies = rig.bodies(cube, rebuild);
    let roles: Vec<BodyRole> = bodies.bodies.iter().map(|body| body.role).collect();
    assert_eq!(roles, [BodyRole::Part, BodyRole::Cavity]);
    let facts = rig.evaluator.state(cube, rebuild).facts;
    assert!(
        facts.starts_with("Drawn anew in steps of 0.1 mm"),
        "{facts}"
    );
}

#[test]
fn a_skin_follows_the_faces_a_repair_numbers_anew() {
    let mut rig = Rig::new();
    // A first triangle without an area, which the repair takes out.
    let mut mesh = cuboid(Vec3::ZERO, Vec3::splat(10.0));
    mesh.faces.insert(0, [0, 0, 1]);
    let (cube, import) = rig.model(mesh);
    let skin = rig.step(cube, import, SKIN, &[]);
    let repair = rig.step(cube, skin, REPAIR, &[]);
    let bodies = rig.bodies(cube, repair);
    let part = &bodies.bodies[0];
    let faces = &part.skin.as_ref().expect("the skin stays").faces;
    assert_eq!(part.mesh.faces.len(), 12);
    assert!((0..12).all(|face| faces.contains(face)));
    assert!(!faces.contains(12));
}
