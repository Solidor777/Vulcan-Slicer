// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::Vec3;
use vulcan_graph::BodyRole;
use vulcan_graph::scene::HOLLOW;

use crate::made::tests::{Rig, cuboid, volume};

#[test]
fn a_hollow_cube_has_a_cavity_body() {
    let mut rig = Rig::new();
    let (cube, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(10.0)));
    let hollow = rig.step(cube, import, HOLLOW, &[]);
    let before = rig.bodies(cube, import);
    let after = rig.bodies(cube, hollow);
    let roles: Vec<BodyRole> = after.bodies.iter().map(|body| body.role).collect();
    assert_eq!(roles, [BodyRole::Part, BodyRole::Cavity]);
    assert!(Arc::ptr_eq(&after.bodies[0].mesh, &before.bodies[0].mesh));
}

#[test]
fn a_cube_with_a_missing_triangle_is_hollowed_on_a_repaired_copy() {
    let mut rig = Rig::new();
    let mut open = cuboid(Vec3::ZERO, Vec3::splat(20.0));
    open.faces.pop();
    let (cube, import) = rig.model(open);
    let hollow = rig.step(cube, import, HOLLOW, &[]);
    let left = volume(&rig.bodies(cube, hollow));
    // A wall of 2 mm leaves a cavity of about 16 mm each way, measured in steps of a grid. A
    // cavity that runs out of the opening leaves far less.
    assert!((left - (8000.0 - 4096.0)).abs() < 250.0, "{left}");
    let warnings = rig.evaluator.state(cube, hollow).warnings;
    let keys: Vec<String> = warnings.iter().map(|one| one.key().to_string()).collect();
    assert_eq!(keys, ["ops.repaired_copy"]);
}
