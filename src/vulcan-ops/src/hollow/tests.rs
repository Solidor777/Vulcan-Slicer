// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::Vec3;
use vulcan_graph::BodyRole;
use vulcan_graph::scene::HOLLOW;

use crate::made::tests::{Rig, cuboid};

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
