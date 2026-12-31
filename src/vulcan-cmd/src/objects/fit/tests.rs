// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec3, Vec3};
use vulcan_graph::Value;
use vulcan_profile::{MachineValues, photon_p1_max};

use crate::fixtures::Scene;

#[test]
fn a_model_over_the_edge_moves_in_and_a_tall_one_shrinks() {
    let machine = MachineValues::of(&photon_p1_max());
    let size = machine.size_mm;
    let margin = 5.0 * size.x / f64::from(machine.pixels[0]);
    let tall = Vec3::new(10.0, 10.0, (1.2 * size.z) as f32);
    let mut scene = Scene::new("fit", &[Vec3::splat(20.0), tall]);
    let [wide, tall] = scene.models[..] else {
        unreachable!("two boxes are two models");
    };
    let bounds = |scene: &Scene, id| scene.engine.world_box(id).unwrap();
    let only = |id| ("objects", Value::RefList(vec![id]));

    let over = size.x + 3.0 - bounds(&scene, wide).max.x;
    let by = ("by", Value::Point3(DVec3::X * over));
    scene.run("object.move", &[only(wide), by]);
    let before = bounds(&scene, wide);
    scene.run("object.move_in", &[only(wide)]);
    let moved = bounds(&scene, wide).min - before.min;
    assert!(
        moved.abs_diff_eq(DVec3::X * -(3.0 + margin), 1e-4),
        "{moved}"
    );

    scene.run("object.scale_to_fit", &[only(tall)]);
    let fitted = bounds(&scene, tall);
    let factor = (fitted.max.z - fitted.min.z) / f64::from((1.2 * size.z) as f32);
    assert!((factor * 1.2 - 1.0).abs() < 1e-3, "{factor}");
    assert!(
        fitted.min.z.abs() < 1e-4,
        "the foot stays: {}",
        fitted.min.z
    );
}
