// SPDX-License-Identifier: AGPL-3.0-only
use glam::Vec3;

use super::*;
use crate::solid::tests::{cuboid as block, run};

/// The box from `low` to `high`.
fn part(low: Vec3, high: Vec3, task: &TaskContext) -> Solid {
    let half = (high - low) / 2.0;
    let edges = [Vec3::X * half.x, Vec3::Y * half.y, Vec3::Z * half.z];
    Solid::of_closed(0, &block(low + half, edges), task).expect("closed")
}

/// A 20 mm cube without the box from 2 mm to 18 mm sideways, whose top is at `top`: a shut hollow
/// below 20 mm, a bowl above.
fn hollowed(top: f32, task: &TaskContext) -> Solid {
    let inside = part(Vec3::splat(2.0), Vec3::new(18.0, 18.0, top), task);
    part(Vec3::ZERO, Vec3::splat(20.0), task)
        .subtract(&inside, task)
        .expect("a solid")
}

/// The volume of `model` filled from the floor of its hollow up by `height`, or `None` where it is
/// open.
fn filled(model: &Solid, height: f64, task: &TaskContext) -> Option<f64> {
    let asked = Fill {
        at: DVec3::new(10.0, 10.0, 2.0),
        height,
    };
    match fill(model, &asked, DVec3::Z, DVec3::ONE, task).expect("a result") {
        Filled::Done(solid) => Some(solid.volume_mm3()),
        Filled::Open => None,
    }
}

#[test]
fn a_shut_hollow_becomes_solid() {
    let volume = run(|task| filled(&hollowed(18.0, task), 0.0, task));
    let volume = volume.expect("the hollow is shut");
    assert!((volume - 8000.0).abs() < 8.0, "{volume}");
}

#[test]
fn a_bowl_is_filled_to_its_rim() {
    let (before, after) = run(|task| {
        let bowl = hollowed(25.0, task);
        (bowl.volume_mm3(), filled(&bowl, 18.0, task))
    });
    let added = after.expect("the rim holds the filling") - before;
    let hollow = 16.0 * 16.0 * 18.0;
    assert!((added - hollow).abs() < 0.001 * hollow, "{added}");
}

#[test]
fn an_open_side_is_reported_and_nothing_is_filled() {
    let volume = run(|task| {
        let slot = part(Vec3::new(8.0, -1.0, 2.0), Vec3::new(12.0, 3.0, 18.0), task);
        let model = hollowed(18.0, task).subtract(&slot, task).expect("a solid");
        filled(&model, 0.0, task)
    });
    assert_eq!(volume, None);
}
