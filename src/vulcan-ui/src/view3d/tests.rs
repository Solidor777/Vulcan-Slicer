// SPDX-License-Identifier: AGPL-3.0-only
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use eframe::egui_wgpu::{RenderState, RendererOptions, WgpuConfiguration};
use egui_kittest::kittest::{NodeT, Queryable};
use glam::{DQuat, DVec2, DVec3};
use vulcan_cmd::Value;
use vulcan_graph::{ObjectId, scene};
use vulcan_render::Camera;

use super::view::{View3dView, plate_point};
use super::{Tool, View3dUiMod, lock};
use crate::ThemeChoice;
use crate::fixtures::PanelBench;
use crate::theme::apply_theme;

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

/// A graphics device as the window makes one, without a surface.
fn graphics() -> RenderState {
    let config = WgpuConfiguration::default();
    let instance = block_on(config.wgpu_setup.new_instance());
    let options = RendererOptions::default();
    block_on(RenderState::create(&config, &instance, None, options)).unwrap()
}

/// The 3D view over an engine of its own.
fn view() -> (PanelBench, View3dUiMod) {
    let ui_mod = View3dUiMod::default();
    let view = View3dView::new(Arc::clone(&ui_mod.shared));
    (PanelBench::new(Box::new(view)), ui_mod)
}

/// Where the point `at` of the mesh of `model` is in the plate, in millimetres.
fn placed(bench: &PanelBench, model: ObjectId, at: DVec3) -> DVec3 {
    let frames = bench.engine().evaluator().frames();
    frames.end(model).transform_point3(at)
}

#[test]
fn a_clicked_model_is_moved_by_its_move_handle() {
    let (mut bench, ui_mod) = view();
    bench.harness.state_mut().gpu = Some(graphics());
    let model = bench.import();
    bench.run("select.set", &[("objects", Value::RefList(Vec::new()))]);
    let screen = |world| {
        ui_mod
            .screen_point(world)
            .expect("the point is in the view")
    };

    // The pick waits for the mesh blocks, so the click is repeated until it lands.
    let on_model = screen(placed(&bench, model, DVec3::splat(2.0)));
    let deadline = Instant::now() + Duration::from_secs(30);
    while bench.engine().session().selection().ids() != [model] {
        assert!(Instant::now() < deadline, "the click selected nothing");
        bench.harness.drag_at(on_model);
        bench.harness.step();
        bench.harness.drop_at(on_model);
        for _ in 0..5 {
            bench.harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    lock(&ui_mod.shared).tool = Tool::Move;
    bench.harness.step();
    let centre = placed(&bench, model, DVec3::splat(5.0));
    let millimetre = f64::from(screen(centre + DVec3::X).distance(screen(centre)));
    // The X arrow is 90 points long.
    let grab = centre + DVec3::X * (60.0 / millimetre);
    let start = screen(grab);
    bench.harness.drag_at(start);
    bench.harness.step();
    for along in [10.0, 20.0] {
        bench.harness.hover_at(screen(grab + DVec3::X * along));
        bench.harness.step();
    }
    bench.harness.drop_at(screen(grab + DVec3::X * 20.0));
    bench.harness.step();
    bench.harness.step();

    let moved = placed(&bench, model, DVec3::splat(5.0)) - centre;
    assert!(
        moved.abs_diff_eq(DVec3::new(20.0, 0.0, 0.0), 0.5),
        "{moved}"
    );
}

#[test]
fn dragging_a_number_moves_several_models_by_what_the_field_shows() {
    let (mut bench, ui_mod) = view();
    let models = [bench.import(), bench.import()];
    let ids = Value::RefList(models.to_vec());
    bench.run("select.set", &[("objects", ids)]);
    lock(&ui_mod.shared).tool = Tool::Move;
    bench.harness.run();
    let at = |bench: &PanelBench| models.map(|model| placed(bench, model, DVec3::ZERO));
    let before = at(&bench);

    let start = bench.harness.get_by_label("Move X").rect().center();
    bench.harness.drag_at(start);
    bench.harness.step();
    for along in [30.0, 60.0, 90.0] {
        bench
            .harness
            .hover_at(start + eframe::egui::vec2(along, 0.0));
        bench.harness.step();
    }
    bench.harness.step();
    let field = bench.harness.get_by_label("Move X");
    let shown = field
        .accesskit_node()
        .numeric_value()
        .expect("a number field");
    assert!(shown > 1.0, "{shown}");
    for (after, before) in at(&bench).into_iter().zip(before) {
        assert!(
            (after - before).abs_diff_eq(DVec3::X * shown, 1e-3),
            "{} for a field showing {shown}",
            after - before
        );
    }
}

#[test]
fn a_press_just_below_the_horizon_does_not_orbit_a_far_point() {
    let camera = Camera {
        eye: DVec3::new(0.0, -200.0, 20.0),
        target: DVec3::new(0.0, 0.0, 20.0),
        up: DVec3::Z,
        ..Camera::fixed()
    };
    let viewport = DVec2::new(800.0, 600.0);
    let below_horizon = DVec2::new(400.0, 302.0);
    assert_eq!(plate_point(&camera, below_horizon, viewport), camera.target);
    let bottom = plate_point(&camera, DVec2::new(400.0, 599.0), viewport);
    assert!(bottom.z.abs() < 1e-9, "{bottom}");
}

/// The numbers of the X, Y and Z fields named `label`, or `None` for one that holds no number.
fn fields(bench: &PanelBench, label: &str) -> [Option<f64>; 3] {
    ["X", "Y", "Z"].map(|axis| {
        let name = format!("{label} {axis}");
        let field = bench.harness.get_by_label(&name);
        field.accesskit_node().numeric_value()
    })
}

#[test]
fn dragging_a_turn_number_turns_several_models_about_the_centre_they_had() {
    let (mut bench, ui_mod) = view();
    let models = [bench.import(), bench.import()];
    // Unequal and apart, so that the box around them moves while they turn.
    let by = Value::Point3(DVec3::new(100.0, 0.0, 0.0));
    let second = Value::RefList(vec![models[1]]);
    bench.run("object.move", &[("objects", second.clone()), ("by", by)]);
    let factor = Value::number(4.0);
    let scale = [
        ("objects", second),
        ("x", factor.clone()),
        ("y", factor.clone()),
        ("z", factor),
    ];
    bench.run("object.scale", &scale);
    bench.run(
        "select.set",
        &[("objects", Value::RefList(models.to_vec()))],
    );
    lock(&ui_mod.shared).tool = Tool::Turn;
    bench.harness.run();
    let corners = [
        DVec3::ZERO,
        DVec3::X * 10.0,
        DVec3::Y * 10.0,
        DVec3::Z * 10.0,
    ];
    let points =
        |bench: &PanelBench| models.map(|model| corners.map(|corner| placed(bench, model, corner)));
    let before = points(&bench);
    let all = before.as_flattened();
    let low = all.iter().copied().reduce(DVec3::min).unwrap();
    let high = all.iter().copied().reduce(DVec3::max).unwrap();
    let centre = (low + high) / 2.0;

    let start = bench.harness.get_by_label("Turn Z").rect().center();
    bench.harness.drag_at(start);
    bench.harness.step();
    for along in [30.0, 60.0, 90.0] {
        bench
            .harness
            .hover_at(start + eframe::egui::vec2(along, 0.0));
        bench.harness.step();
    }
    bench.harness.step();
    let shown = fields(&bench, "Turn")[2].expect("a number field");
    assert!(shown > 10.0, "{shown}");
    let turn = DQuat::from_rotation_z(shown.to_radians());
    for (after, before) in points(&bench).as_flattened().iter().zip(all) {
        let wanted = centre + turn * (*before - centre);
        assert!(
            after.abs_diff_eq(wanted, 0.05),
            "{after} instead of {wanted}"
        );
    }
}

#[test]
fn a_refused_number_stays_with_its_tool_and_selection() {
    let (mut bench, ui_mod) = view();
    let other = bench.import();
    let model = bench.import();
    lock(&ui_mod.shared).tool = Tool::Scale;
    bench.harness.run();
    bench.harness.get_by_label("Scale X").click();
    bench.harness.run();
    bench
        .harness
        .event(eframe::egui::Event::Text("0".to_owned()));
    bench.harness.run();
    bench.harness.key_press(eframe::egui::Key::Enter);
    bench.harness.run();
    assert_eq!(fields(&bench, "Scale")[0], None, "0 is refused");

    lock(&ui_mod.shared).tool = Tool::Move;
    bench.harness.run();
    assert!(
        fields(&bench, "Move")[0].is_some(),
        "Move shows its own value"
    );
    lock(&ui_mod.shared).tool = Tool::Scale;
    bench.run("select.set", &[("objects", Value::RefList(vec![other]))]);
    assert_eq!(fields(&bench, "Scale")[0], Some(100.0));
    bench.run("select.set", &[("objects", Value::RefList(vec![model]))]);
    assert_eq!(fields(&bench, "Scale")[0], None, "the text stays");
}

#[test]
fn selecting_a_model_keeps_the_height_of_the_number_row() {
    let (mut bench, ui_mod) = view();
    apply_theme(&bench.harness.ctx, ThemeChoice::Dark);
    let model = bench.import();
    for tool in [Tool::Move, Tool::Turn, Tool::Scale] {
        lock(&ui_mod.shared).tool = tool;
        let mut top_with = |selected: &[ObjectId]| {
            bench.run(
                "select.set",
                &[("objects", Value::RefList(selected.to_vec()))],
            );
            let drawn = lock(&ui_mod.shared).drawn;
            drawn.expect("the view was drawn").1.top()
        };
        let (without, with) = (top_with(&[]), top_with(&[model]));
        assert_eq!(without, with, "{tool:?}");
    }
}

#[test]
fn showing_a_step_keeps_the_picture_still() {
    let (mut bench, ui_mod) = view();
    let model = bench.import();
    let import = scene::steps_of(bench.engine().session().editor().document(), model)[0];
    let drawn = || lock(&ui_mod.shared).drawn.expect("the view was drawn");
    let before = drawn();
    let step = ("step", Value::Ref(Some(import)));
    bench.run("step.show", &[("model", Value::Ref(Some(model))), step]);
    assert_eq!(drawn(), before);

    bench.harness.get_by_label("Show final").click();
    bench.harness.run();
    assert!(bench.engine().session().shown().is_empty());
}
