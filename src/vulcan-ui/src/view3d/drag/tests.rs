// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec2, DVec3};
use vulcan_cmd::Value;
use vulcan_graph::frames::turn_angles;
use vulcan_graph::{ObjectId, Unit};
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

/// The lowest and the highest corner of the box round each of `models`.
fn boxes(bench: &PanelBench, models: [ObjectId; 2]) -> [DVec3; 4] {
    let [a, b] = models.map(|model| bench.engine().world_box(model).unwrap());
    [a.min, a.max, b.min, b.max]
}

#[test]
fn several_models_turned_by_the_ring_end_where_the_typed_angle_puts_them() {
    let (mut bench, ui_mod) = view_with_commands();
    let models = [
        bench.import_boxes(&[[[0.0; 3], [10.0, 10.0, 30.0]]]),
        bench.import_boxes(&[[[0.0; 3], [20.0, 20.0, 5.0]]]),
    ];
    let second = Value::RefList(vec![models[1]]);
    let by = Value::Point3(DVec3::new(0.0, 40.0, 0.0));
    bench.run("object.move", &[("objects", second), ("by", by)]);
    bench.run(
        "select.set",
        &[("objects", Value::RefList(models.to_vec()))],
    );
    bench.wait_for_steps();
    pick_tool(&mut bench, "turn");
    bench.run("view.frame", &[]);

    let (camera, rect, _) = lock(&ui_mod.shared).drawn.unwrap();
    let viewport = DVec2::new(rect.width().into(), rect.height().into());
    let [a, b] = models.map(|model| bench.engine().world_box(model).unwrap());
    let centre = a.union(b).centre();
    let gizmo = Gizmo {
        mode: GizmoMode::Turn,
        centre,
        axes: glam::DMat3::IDENTITY,
        snap: GizmoSnap::default(),
    };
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
    drag(&mut bench, from, from + eframe::egui::vec2(40.0, 40.0));
    bench.wait_for_steps();
    let dragged = boxes(&bench, models);
    let matrix = bench.engine().evaluator().frames().end(models[0]).matrix3;
    let angles = turn_angles(matrix, DVec3::ZERO);
    assert!(angles.x.abs() > 0.05, "{angles}");

    bench.run("edit.undo", &[]);
    bench.wait_for_steps();
    let millimetres = |value| Value::Number {
        value,
        unit: Unit::Millimetre,
    };
    bench.run(
        "object.turn",
        &[
            ("objects", Value::RefList(models.to_vec())),
            ("by", Value::Rotation(angles)),
            (
                "centre",
                Value::List(centre.to_array().map(millimetres).to_vec()),
            ),
            ("keep_on_plate", Value::Bool(true)),
        ],
    );
    bench.wait_for_steps();
    for (dragged, typed) in dragged.iter().zip(boxes(&bench, models)) {
        assert!(dragged.abs_diff_eq(typed, 1e-6), "{dragged} {typed}");
    }
}
