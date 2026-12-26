// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec3, Vec3};
use vulcan_graph::Value;

use crate::ghosts::tests::{Scene, link, spot};

/// The sentence of each problem.
fn texts(scene: &Scene) -> Vec<String> {
    let registry = scene.engine.session().registry();
    scene
        .engine
        .problems()
        .iter()
        .map(|problem| registry.text(&problem.text))
        .collect()
}

#[test]
fn a_place_that_moved_or_went_is_listed() {
    let mut scene = Scene::new("places", &[Vec3::splat(20.0), Vec3::splat(6.0)]);
    let [block, small] = scene.models[..] else {
        unreachable!();
    };
    let kind = Value::Text("step.hollow".to_owned());
    scene.run("step.add", &[("model", link(block)), ("kind", kind)]);
    let hole = spot(DVec3::new(17.0, 6.0, 20.0), DVec3::Z);
    scene.run("shape.add_hole", &[("model", link(block)), ("spot", hole)]);
    let here = spot(DVec3::new(3.0, 3.0, 0.0), DVec3::NEG_Z);
    let there = spot(DVec3::new(20.0, 10.0, 10.0), DVec3::X);
    scene.run(
        "object.attach",
        &[
            ("model", link(small)),
            ("here", here),
            ("to", link(block)),
            ("there", there),
        ],
    );
    assert!(texts(&scene).is_empty(), "{:?}", texts(&scene));

    // A cut before the other steps takes away the side of the block beyond 14 mm.
    let import = link(scene.step(block, "step.import"));
    let kind = Value::Text("step.cut".to_owned());
    scene.run(
        "step.add",
        &[("model", link(block)), ("kind", kind), ("after", import)],
    );
    let cut = scene.step(block, "step.cut");
    for (setting, value) in [
        ("at", Value::Point3(DVec3::new(14.0, 0.0, 0.0))),
        ("normal", Value::Point3(DVec3::X)),
        ("keep", Value::Choice("this".to_owned())),
    ] {
        let setting = Value::Text(setting.to_owned());
        scene.run(
            "step.set",
            &[("step", link(cut)), ("name", setting), ("value", value)],
        );
    }
    assert_eq!(
        texts(&scene),
        [
            "Hole 1 has lost its place.",
            "The attachment of box1 has lost its place.",
        ]
    );

    for _ in 0..4 {
        scene.run("edit.undo", &[]);
    }
    assert!(texts(&scene).is_empty(), "{:?}", texts(&scene));
}
