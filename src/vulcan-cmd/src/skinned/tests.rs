// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::{DVec3, Vec3};
use vulcan_graph::{ObjectId, Value};

use crate::ghosts::tests::{Scene, link};

/// The mesh with the skin of the first body of `model`, once the work for it has ended.
fn skinned(scene: &mut Scene, model: ObjectId) -> Arc<vulcan_geom::Mesh> {
    // The first call starts the work that the pump then ends.
    scene.engine.skinned(model);
    scene.settle();
    scene.engine.skinned(model)[0].clone().unwrap()
}

#[test]
fn a_skinned_mesh_is_made_once() {
    let mut scene = Scene::new("skinned", &[Vec3::splat(10.0)]);
    let block = scene.models[0];
    let kind = Value::Text("step.skin".to_owned());
    scene.run("step.add", &[("model", link(block)), ("kind", kind)]);
    let made = skinned(&mut scene, block);

    let by = Value::Point3(DVec3::new(5.0, 0.0, 0.0));
    let objects = Value::RefList(vec![block]);
    scene.run("object.move", &[("objects", objects), ("by", by)]);
    assert!(Arc::ptr_eq(&made, &skinned(&mut scene, block)));

    let step = scene.step(block, "step.skin");
    let seed = [
        ("step", link(step)),
        ("name", Value::Text("seed".to_owned())),
        ("value", Value::Int(2)),
    ];
    scene.run("step.set", &seed);
    assert!(!Arc::ptr_eq(&made, &skinned(&mut scene, block)));
}
