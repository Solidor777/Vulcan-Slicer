// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec2, DVec3};
use vulcan_cmd::Value;
use vulcan_graph::ObjectId;
use vulcan_render::{Axis, Gizmo, GizmoMode, GizmoSnap, Handle};

use super::super::lock;
use super::super::tests::{drag, on_screen, pick_tool, view_with_commands};
use crate::fixtures::PanelBench;

/// The height of the lowest corner of `model`, millimetres.
fn lowest(bench: &PanelBench, model: ObjectId) -> f64 {
    bench.engine().world_box(model).unwrap().min.z
}

/// Turns a box that stands on the plate by the ring about X, with "Keep on plate" `keep`, and
/// returns the height of its lowest corner.
fn turned_by_the_ring(keep: bool) -> f64 {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import_boxes(&[[[0.0; 3], [20.0, 20.0, 20.0]]]);
    bench.wait_for_steps();
    bench.run("view.keep_on_plate", &[("on", Value::Bool(keep))]);
    pick_tool(&mut bench, "turn");
    bench.run("view.frame", &[]);
    assert!(lowest(&bench, model).abs() < 1e-6);

    let (camera, rect, _) = lock(&ui_mod.shared).drawn.unwrap();
    let viewport = DVec2::new(rect.width().into(), rect.height().into());
    let gizmo = Gizmo {
        mode: GizmoMode::Turn,
        centre: bench.engine().world_box(model).unwrap().centre(),
        axes: glam::DMat3::IDENTITY,
        snap: GizmoSnap::default(),
    };
    // A place where only the ring about X is under the pointer.
    let from = gizmo
        .drawing(&camera, viewport, None, &vulcan_render::Palette::PRINT)
        .lines
        .iter()
        .map(|line| line.from)
        .find(|&point: &DVec3| {
            let at = camera.project(point, viewport).unwrap();
            gizmo.hit(&camera, viewport, at) == Some(Handle::Ring(Axis::X))
        })
        .unwrap();
    let from = on_screen(&ui_mod, from);
    drag(&mut bench, from, from + eframe::egui::vec2(30.0, 30.0));
    bench.wait_for_steps();
    let size = bench.engine().world_box(model).unwrap().size();
    assert!(size.z > 21.0, "the box was turned: {size}");
    lowest(&bench, model)
}

#[test]
fn a_handle_turn_keeps_the_model_on_the_plate() {
    let kept = turned_by_the_ring(true);
    assert!(kept.abs() < 1e-6, "{kept}");
    let left = turned_by_the_ring(false);
    assert!(left.abs() > 0.1, "{left}");
}
