// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec3, Vec3};
use vulcan_graph::Value;
use vulcan_graph::scene::{CUT, OTHER_PIECE, steps_of};

use crate::made::tests::{Rig, cuboid, volume};

#[test]
fn both_halves_come_from_one_cut() {
    let mut rig = Rig::new();
    let (lower, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(10.0)));
    let at = |z: f64| Value::Point3(DVec3::new(0.0, 0.0, z));
    let cut = rig.step(lower, import, CUT, &[("at", at(4.0))]);
    let upper = rig.other_model(lower, cut);
    let piece = steps_of(rig.editor.document(), upper)
        .into_iter()
        .find(|&step| {
            let object = rig.editor.document().object(step).unwrap();
            object.kind().to_string() == OTHER_PIECE
        })
        .unwrap();
    let volumes = |rig: &Rig| {
        (
            volume(&rig.bodies(lower, cut)),
            volume(&rig.bodies(upper, piece)),
        )
    };
    let (below, above) = volumes(&rig);
    assert!((below - 400.0).abs() < 0.01 && (above - 600.0).abs() < 0.01);
    rig.set(cut, "at", at(7.0));
    let (below, above) = volumes(&rig);
    assert!((below - 700.0).abs() < 0.01 && (above - 300.0).abs() < 0.01);
}
