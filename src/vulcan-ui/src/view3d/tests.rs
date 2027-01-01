// SPDX-License-Identifier: AGPL-3.0-only
use std::f64::consts::FRAC_PI_2;
use std::future::Future;
use std::pin::pin;
use std::sync::mpsc;
use std::sync::{Arc, LazyLock, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui::mutex::RwLock;
use eframe::egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, Shape, Ui};
use eframe::egui_wgpu::{RenderState, Renderer, RendererOptions, WgpuConfiguration};
use egui_kittest::kittest::{NodeT, Queryable};
use glam::{DAffine3, DQuat, DVec2, DVec3, Vec3};
use vulcan_cmd::engine::Engine;
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::supports::ghost::GhostAsk;
use vulcan_cmd::{Action, KeyChord, Mod, Platform, Value};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::view::Projection;
use vulcan_graph::{KindId, ObjectId, Unit, built_in_name, scene};
use vulcan_render::{Camera, CutPlane, LayerColours, Look};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::holes::{Target, cast};
use super::look::layer_colours;
use super::view::{View3dView, plate_point};
use super::{Tool, View3dUiMod, lock};
use crate::control::take_unanswered;
use crate::fixtures::{CUP, PanelBench, scratch_dir};
use crate::lists::issues::IssuesPanel;
use crate::panel_context::plate_of;
use crate::support::{RePlace, ask_re_place};
use crate::theme::{Base, Role, Themes, apply_theme, stock};
use crate::{PanelContext, PanelView, ThemeChoice};

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

/// A graphics device as the window makes one, without a surface, and a renderer of its own. A
/// graphics driver can fail while it opens a device, so the tests share one.
pub(super) fn graphics() -> RenderState {
    static SHARED: LazyLock<RenderState> = LazyLock::new(|| {
        let config = WgpuConfiguration::default();
        let instance = block_on(config.wgpu_setup.new_instance());
        let options = RendererOptions::default();
        block_on(RenderState::create(&config, &instance, None, options)).unwrap()
    });
    let shared = SHARED.clone();
    let options = RendererOptions::default();
    let renderer = Renderer::new(&shared.device, shared.target_format, options);
    RenderState {
        renderer: Arc::new(RwLock::new(renderer)),
        ..shared
    }
}

/// The 3D view over an engine of its own.
fn view() -> (PanelBench, View3dUiMod) {
    let ui_mod = View3dUiMod::default();
    let view = View3dView::new(Arc::clone(&ui_mod.shared));
    (PanelBench::new(Box::new(view)), ui_mod)
}

/// Where the point `at` of the mesh of `model` is in the plate, in millimetres.
pub(super) fn placed(bench: &PanelBench, model: ObjectId, at: DVec3) -> DVec3 {
    let frames = bench.engine().evaluator().frames();
    frames.end(model).transform_point3(at)
}

/// The 3D view over an engine that also has the view's commands.
pub(super) fn view_with_commands() -> (PanelBench, View3dUiMod) {
    let ui_mod = View3dUiMod::default();
    let view = View3dView::new(Arc::clone(&ui_mod.shared));
    let mods: Vec<Box<dyn Mod>> = vec![Box::new(ui_mod.clone())];
    (PanelBench::with_mods(Box::new(view), mods), ui_mod)
}

#[test]
fn a_click_on_a_flat_area_lays_the_model_on_it() {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    bench.run(
        "view.tool",
        &[("tool", Value::Choice("lay_on_face".to_owned()))],
    );
    // The front face of the tetrahedron, which looks along -Y.
    let on_front = DVec3::new(3.0, 0.0, 3.0);
    let normal_now = |bench: &PanelBench| {
        let frame = bench.engine().evaluator().frames().end(model);
        frame.matrix3.inverse().transpose() * DVec3::NEG_Y
    };

    // The areas need the hull, which a worker works out, so the click is repeated until it lands.
    let deadline = Instant::now() + Duration::from_secs(300);
    while !normal_now(&bench)
        .normalize()
        .abs_diff_eq(DVec3::NEG_Z, 1e-6)
    {
        assert!(Instant::now() < deadline, "the click laid nothing");
        let at = placed(&bench, model, on_front);
        let at = ui_mod.screen_point(at).expect("the face is in the view");
        bench.harness.drag_at(at);
        bench.harness.step();
        bench.harness.drop_at(at);
        for _ in 0..5 {
            bench.harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    bench.wait_for_steps();
    let lowest = placed(&bench, model, on_front).z;
    assert!(lowest.abs() < 1e-6, "{lowest}");
}

/// The view with commands over a model, with a resin whose layers are 0.05 mm, in Preview.
fn view_of_layers() -> (PanelBench, View3dUiMod) {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    bench.pick_resin();
    ui_mod.set_in_preview(true);
    // The number of layers follows from the hull, which a worker works out beside the steps.
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the layers are counted", |engine| {
        engine.slice(plate).layers > 0
    });
    (bench, ui_mod)
}

#[test]
fn what_preview_cuts_never_reaches_prepare_or_the_project() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    ui_mod.set_in_preview(true);
    bench.draw();

    // With no layer height there is no layer to cut at.
    let cut = lock(&ui_mod.shared).drawn.and_then(|(.., cut)| cut);
    assert!(cut.is_none(), "{cut:?}");
    // What a project saved now holds.
    assert_eq!(bench.engine().session().view_state().section, None);
}

#[test]
fn a_notch_of_the_wheel_over_the_slider_is_one_layer_and_ten_with_shift() {
    let (mut bench, _ui_mod) = view_of_layers();
    let layer = |bench: &PanelBench| bench.engine().session().view_state().layer;
    bench.run("view.layer", &[("layer", Value::Int(20))]);
    let below_box = bench.harness.get_by_label("Layer").rect().center_bottom();
    bench
        .harness
        .hover_at(below_box + eframe::egui::vec2(0.0, 100.0));
    bench.draw();

    let notch = |bench: &mut PanelBench, up: f32, modifiers| {
        bench.harness.event(eframe::egui::Event::MouseWheel {
            unit: eframe::egui::MouseWheelUnit::Line,
            delta: eframe::egui::vec2(0.0, up),
            phase: eframe::egui::TouchPhase::Move,
            modifiers,
            source: eframe::egui::MouseWheelSource::Unknown,
        });
        // The wheel's smoothing, if it is read, has run out by the end.
        bench.draw();
        layer(bench)
    };
    let none = eframe::egui::Modifiers::NONE;
    assert_eq!(notch(&mut bench, 1.0, none), 21);
    assert_eq!(notch(&mut bench, -1.0, none), 20);
    assert_eq!(notch(&mut bench, 1.0, eframe::egui::Modifiers::SHIFT), 30);
}

#[test]
fn the_slider_and_the_cut_show_the_same_layer() {
    let (mut bench, ui_mod) = view_of_layers();

    bench.run("view.layer", &[("layer", Value::Int(5))]);
    bench.draw();

    let cut = lock(&ui_mod.shared).drawn.and_then(|(.., cut)| cut);
    let cut = cut.expect("the view is cut in Preview");
    assert_eq!(cut.normal, DVec3::Z);
    assert!((cut.at.z - 0.275).abs() < 1e-9, "{}", cut.at.z);
    // The box counts the layers from 1.
    let shown = bench.harness.get_by_label("Layer");
    assert_eq!(shown.accesskit_node().value().as_deref(), Some("6"));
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
    let deadline = Instant::now() + Duration::from_secs(300);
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
    // The centre of several models follows from their results.
    bench.wait_for_steps();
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
    // Turned, so that the box around its shape is smaller than the box around its turned box.
    let turned = Value::Rotation(DVec3::new(0.5, 0.6, 0.7));
    let second = ("objects", Value::RefList(vec![models[1]]));
    bench.run("object.turn", &[second, ("by", turned)]);
    bench.run(
        "select.set",
        &[("objects", Value::RefList(models.to_vec()))],
    );
    lock(&ui_mod.shared).tool = Tool::Turn;
    // The centre of several models follows from their results.
    bench.wait_for_steps();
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

    let start = bench.harness.get_by_label("Rotate Z").rect().center();
    bench.harness.drag_at(start);
    bench.harness.step();
    for along in [30.0, 60.0, 90.0] {
        bench
            .harness
            .hover_at(start + eframe::egui::vec2(along, 0.0));
        bench.harness.step();
    }
    bench.harness.step();
    let shown = fields(&bench, "Rotate")[2].expect("a number field");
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

/// A model with two Place steps of which the second turns it 90 degrees about Z, the first one
/// selected and the final model shown. The first turns it by `first`, in radians.
fn turned_by_a_later_step(bench: &mut PanelBench, first: DVec3) -> (ObjectId, [ObjectId; 2]) {
    let model = bench.import();
    let steps =
        |bench: &PanelBench| scene::steps_of(bench.engine().session().editor().document(), model);
    bench.run("object.turn", &[("by", Value::Rotation(first))]);
    let add = [
        ("model", Value::Ref(Some(model))),
        ("kind", Value::Text(scene::PLACE.to_owned())),
    ];
    bench.run("step.add", &add);
    let quarter = DVec3::new(0.0, 0.0, FRAC_PI_2);
    bench.run("object.turn", &[("by", Value::Rotation(quarter))]);
    let [_, earlier, later] = steps(bench)[..] else {
        panic!("an import and two places");
    };
    let chosen = [
        ("objects", Value::RefList(vec![model])),
        ("step", Value::Ref(Some(earlier))),
    ];
    bench.run("select.set", &chosen);
    (model, [earlier, later])
}

#[test]
fn a_turn_ring_of_an_earlier_step_turns_the_model_about_its_own_axis() {
    let (mut bench, ui_mod) = view();
    let (model, _) = turned_by_a_later_step(&mut bench, DVec3::ZERO);
    lock(&ui_mod.shared).tool = Tool::Turn;
    // The model turns about its centre, which keeping it on the plate would raise.
    lock(&ui_mod.shared).keep_on_plate = false;
    bench.draw();
    let screen = |world| {
        ui_mod
            .screen_point(world)
            .expect("the point is in the view")
    };
    let pivot = DVec3::splat(5.0);
    let centre = placed(&bench, model, pivot);
    let (camera, rect, _) = lock(&ui_mod.shared).drawn.expect("the view was drawn");
    let size = DVec2::new(rect.width().into(), rect.height().into());
    let before = bench.engine().evaluator().frames().clone();

    // The X ring is 80 points wide and lies across the X axis.
    let radius = 80.0 * camera.pixel_size_at(centre, size);
    let on_ring = |angle: f64| centre + DVec3::new(0.0, angle.cos(), angle.sin()) * radius;
    bench.harness.drag_at(screen(on_ring(0.3)));
    bench.harness.step();
    bench.harness.hover_at(screen(on_ring(0.9)));
    bench.harness.step();
    bench.harness.drop_at(screen(on_ring(0.9)));
    bench.draw();

    let after = bench.engine().evaluator().frames().end(model);
    let turned = after.matrix3 * before.end(model).matrix3.inverse();
    let (axis, angle) = DQuat::from_mat3(&turned).to_axis_angle();
    assert!(angle > 0.3, "{angle}");
    assert!(axis.abs_diff_eq(DVec3::X, 1e-3), "{axis}");
    let still = placed(&bench, model, pivot);
    assert!(still.abs_diff_eq(centre, 1e-6), "{still}");
}

#[test]
fn the_turn_numbers_of_an_earlier_step_are_about_the_axes_on_screen() {
    let (mut bench, ui_mod) = view();
    let first = DVec3::new(20.0_f64.to_radians(), 0.0, 0.0);
    let (model, _) = turned_by_a_later_step(&mut bench, first);
    lock(&ui_mod.shared).tool = Tool::Turn;
    bench.draw();
    let shown = |bench: &PanelBench| fields(bench, "Rotate").map(|field| field.expect("a number"));
    let [x, y, z] = shown(&bench);
    assert!(
        x.abs() < 1e-6 && (y - 20.0).abs() < 1e-6 && z.abs() < 1e-6,
        "{x} {y} {z}"
    );
    let linear = |bench: &PanelBench| bench.engine().evaluator().frames().end(model).matrix3;
    let before = linear(&bench);

    let start = bench.harness.get_by_label("Rotate Y").rect().center();
    bench.harness.drag_at(start);
    bench.harness.step();
    for along in [30.0, 60.0] {
        bench
            .harness
            .hover_at(start + eframe::egui::vec2(along, 0.0));
        bench.harness.step();
    }
    bench.harness.drop_at(start + eframe::egui::vec2(60.0, 0.0));
    bench.draw();

    let now = shown(&bench)[1];
    assert!(now > 25.0, "{now}");
    let turn = DQuat::from_rotation_y((now - 20.0).to_radians());
    let turned = linear(&bench) * before.inverse();
    assert!(
        DQuat::from_mat3(&turned).angle_between(turn) < 1e-3,
        "{turned}"
    );
}

#[test]
fn a_large_turn_of_an_earlier_step_reads_as_one_number() {
    let (mut bench, ui_mod) = view();
    turned_by_a_later_step(&mut bench, DVec3::new(140.0_f64.to_radians(), 0.0, 0.0));
    lock(&ui_mod.shared).tool = Tool::Turn;
    bench.draw();
    let [x, y, z] = fields(&bench, "Rotate").map(|field| field.expect("a number"));
    assert!(
        x.abs() < 1e-6 && (y - 140.0).abs() < 1e-6 && z.abs() < 1e-6,
        "{x} {y} {z}"
    );
}

#[test]
fn a_frozen_later_step_leaves_the_turn_numbers_of_the_step_itself() {
    let (mut bench, ui_mod) = view();
    let first = DVec3::new(20.0_f64.to_radians(), 0.0, 0.0);
    let (_, [_, later]) = turned_by_a_later_step(&mut bench, first);
    // Only a step that has its result can be frozen.
    bench.wait_for_steps();
    bench.run("step.freeze", &[("step", Value::Ref(Some(later)))]);
    lock(&ui_mod.shared).tool = Tool::Turn;
    bench.draw();
    // The frozen step keeps the model where it is, so nothing turns the axes on screen.
    let x = fields(&bench, "Rotate")[0].expect("a number");
    assert!((x - 20.0).abs() < 1e-6, "{x}");
}

#[test]
fn a_refused_number_stays_with_its_tool_and_selection() {
    let (mut bench, ui_mod) = view();
    let other = bench.import();
    let model = bench.import();
    lock(&ui_mod.shared).tool = Tool::Scale;
    bench.draw();
    bench.harness.get_by_label("Scale X").click();
    bench.draw();
    bench
        .harness
        .event(eframe::egui::Event::Text("0".to_owned()));
    bench.draw();
    bench.harness.key_press(eframe::egui::Key::Enter);
    bench.draw();
    assert_eq!(fields(&bench, "Scale")[0], None, "0 is refused");

    lock(&ui_mod.shared).tool = Tool::Move;
    bench.draw();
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
    let themes = Themes::load(&scratch_dir(), Base::Dark);
    apply_theme(&bench.harness.ctx, &ThemeChoice::Dark, &themes);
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
    bench.draw();
    assert!(bench.engine().session().shown().is_empty());
}

/// Draws frame after frame until `done`, which `what` names.
pub(super) fn frames_until(bench: &mut PanelBench, what: &str, done: impl Fn(&Engine) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !done(bench.engine()) {
        assert!(Instant::now() < deadline, "{what}");
        bench.harness.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The view with commands in the Support workspace, with a picture, over the tetrahedron.
fn view_of_supports() -> (PanelBench, View3dUiMod, ObjectId) {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    let model = bench.import();
    bench.wait_for_steps();
    ui_mod.set_in_support(true);
    bench.draw();
    (bench, ui_mod, model)
}

/// The spots of the tips of `model`.
fn tips(engine: &Engine, model: ObjectId) -> Vec<DVec3> {
    let supports = engine.evaluator().supports(model, None).ok().flatten();
    supports.map_or_else(Vec::new, |supports| {
        supports.set.tips.iter().map(|tip| tip.spot.at).collect()
    })
}

/// Puts a support under the flat bottom of the tetrahedron, at `at`.
fn support_under(bench: &mut PanelBench, model: ObjectId, at: DVec3) {
    let spot = Value::Spot {
        at,
        facing: DVec3::NEG_Z,
        origin: 0,
    };
    bench.run("support.place", &[("spot", spot)]);
    frames_until(bench, "the support is made", |engine| {
        tips(engine, model).len() == 1 && engine.is_settled()
    });
}

/// Where `at`, in the imported coordinates of `model`, is in the world, raised by the supports.
fn lifted(bench: &PanelBench, model: ObjectId, at: DVec3) -> DVec3 {
    let supports = bench.engine().evaluator().supports(model, None);
    let lift_mm = supports.unwrap().map_or(0.0, |held| held.set.base.lift_mm);
    placed(bench, model, at) + DVec3::Z * f64::from(lift_mm)
}

pub(super) fn on_screen(ui_mod: &View3dUiMod, world: DVec3) -> Pos2 {
    ui_mod
        .screen_point(world)
        .expect("the point is in the view")
}

/// Drags the primary button from `from` to `to` over a few frames.
pub(super) fn drag(bench: &mut PanelBench, from: Pos2, to: Pos2) {
    bench.harness.drag_at(from);
    bench.harness.step();
    bench.harness.hover_at(from.lerp(to, 0.5));
    bench.harness.step();
    bench.harness.hover_at(to);
    bench.harness.step();
    bench.harness.drop_at(to);
    bench.harness.step();
}

pub(super) fn look_from(bench: &mut PanelBench, side: &str) {
    bench.run("view.side", &[("side", Value::Choice(side.to_owned()))]);
    bench.draw();
}

#[test]
fn a_click_adds_a_support_where_the_ghost_stands() {
    let (mut bench, ui_mod, model) = view_of_supports();
    let add = Value::Choice("add".to_owned());
    bench.run("view.support_tool", &[("tool", add)]);
    look_from(&mut bench, "bottom");
    let at = on_screen(&ui_mod, placed(&bench, model, DVec3::new(3.0, 3.0, 0.0)));
    bench.harness.hover_at(at);
    frames_until(&mut bench, "the ghost stands", |engine| {
        engine.ghost().is_some_and(|ghost| ghost.made.is_ok())
    });
    let ghost = bench.engine().ghost().unwrap();
    let spot = ghost.edit.as_ref().unwrap();
    let Some(&Value::Spot { at: stood, .. }) = spot.values.get(&built_in_name("spot")) else {
        panic!("the ghost has a spot");
    };
    assert!(tips(bench.engine(), model).is_empty());

    bench.harness.drag_at(at);
    bench.harness.step();
    bench.harness.drop_at(at);
    frames_until(&mut bench, "the click added nothing", |engine| {
        !tips(engine, model).is_empty()
    });
    let made = tips(bench.engine(), model);
    assert_eq!(made.len(), 1);
    assert!(made[0].distance(stood) < 1e-6, "{stood} {}", made[0]);
}

#[test]
fn a_box_takes_supports_behind_the_model() {
    let (mut bench, ui_mod, model) = view_of_supports();
    support_under(&mut bench, model, DVec3::new(3.0, 3.0, 0.0));
    // From above the model hides its support.
    look_from(&mut bench, "top");
    let low = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(-2.0, -2.0, 0.0)));
    let high = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(11.0, 11.0, 0.0)));
    assert!(bench.engine().session().supports().spots.is_empty());

    drag(&mut bench, low, high);
    frames_until(&mut bench, "the box took nothing", |engine| {
        !engine.session().supports().spots.is_empty()
    });
    let chosen = bench.engine().session().supports();
    assert_eq!(chosen.model, Some(model));
    assert_eq!(chosen.spots.len(), 1);
}

#[test]
fn a_dragged_tip_is_one_edit() {
    let (mut bench, ui_mod, model) = view_of_supports();
    let start = DVec3::new(2.0, 2.0, 0.0);
    support_under(&mut bench, model, start);
    let spot = Value::Spot {
        at: start,
        facing: DVec3::NEG_Z,
        origin: 0,
    };
    bench.run("support.select", &[("spots", Value::List(vec![spot]))]);
    // From below and in front, the tip is clear of its foot.
    let target = lifted(&bench, model, DVec3::new(3.0, 3.0, 0.0));
    let degrees = |value: f64| Value::Number {
        value: value.to_radians(),
        unit: Unit::Radian,
    };
    bench.run(
        "camera.set",
        &[
            ("camera", Value::Choice("free".to_owned())),
            ("eye", Value::Point3(target + DVec3::new(0.0, -30.0, -25.0))),
            ("target", Value::Point3(target)),
            ("up", Value::Point3(DVec3::Z)),
            ("projection", Value::Choice("perspective".to_owned())),
            ("fov", degrees(30.0)),
        ],
    );
    bench.draw();
    let from = on_screen(&ui_mod, lifted(&bench, model, start));
    let to = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(5.0, 3.0, 0.0)));

    drag(&mut bench, from, to);
    frames_until(&mut bench, "the drag moved nothing", |engine| {
        tips(engine, model)
            .iter()
            .any(|tip| tip.distance(start) > 1.0)
    });
    for _ in 0..20 {
        bench.harness.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.wait_for_steps();
    let document = bench.engine().session().editor().document();
    let edits: Vec<String> = scene::steps_of(document, model)
        .into_iter()
        .filter_map(|step| document.object(step))
        .filter_map(|step| match step.value(&built_in_name("edits")) {
            Some(Value::Items(edits)) => Some(edits),
            _ => None,
        })
        .flatten()
        .map(|item| item.kind.as_str().to_owned())
        .collect();
    assert_eq!(edits, ["add", "move_tip"]);
    bench.run("edit.undo", &[]);
    frames_until(&mut bench, "one undo takes the drag back", |engine| {
        let made = tips(engine, model);
        made.len() == 1 && made[0].distance(start) < 1e-6
    });
}

/// Looks from `side` in the Support workspace with the Add tool.
fn add_from(bench: &mut PanelBench, side: &str) {
    let add = Value::Choice("add".to_owned());
    bench.run("view.support_tool", &[("tool", add)]);
    look_from(bench, side);
}

/// Cuts the models open along `axis` at `at_mm`.
fn cut(bench: &mut PanelBench, axis: &str, at_mm: f64) {
    bench.run(
        "view.section",
        &[
            ("on", Value::Choice("on".to_owned())),
            ("axis", Value::Choice(axis.to_owned())),
            ("position", Value::List(vec![Value::mm(at_mm)])),
        ],
    );
    bench.draw();
}

fn click(bench: &mut PanelBench, at: Pos2) {
    bench.harness.drag_at(at);
    bench.harness.step();
    bench.harness.drop_at(at);
    bench.harness.step();
}

/// Draws until the models show where they stand, as a click meets only what is drawn.
fn until_drawn(bench: &mut PanelBench) {
    let deadline = Instant::now() + Duration::from_secs(300);
    bench.harness.step();
    while painted(bench, "Updating") {
        assert!(Instant::now() < deadline, "the models are not drawn");
        std::thread::sleep(Duration::from_millis(5));
        bench.harness.step();
    }
}

/// Draws long enough for a ghost to be worked out, and until each click has had its effect.
pub(super) fn settle(bench: &mut PanelBench) {
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut frames = 0;
    let mut unanswered = true;
    while frames < 40 || unanswered {
        assert!(Instant::now() < deadline, "a click was never answered");
        take_unanswered(&bench.harness.ctx);
        bench.harness.step();
        unanswered = take_unanswered(&bench.harness.ctx);
        frames += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn what_the_cross_section_takes_away_is_neither_picked_nor_given_a_support() {
    let (mut bench, ui_mod, model) = view_of_supports();
    let kept = DVec3::new(1.5, 2.0, 0.0);
    let gone = DVec3::new(6.0, 2.0, 0.0);
    support_under(&mut bench, model, kept);
    let spot = Value::Spot {
        at: gone,
        facing: DVec3::NEG_Z,
        origin: 0,
    };
    bench.run("support.place", &[("spot", spot)]);
    frames_until(&mut bench, "the second support is made", |engine| {
        tips(engine, model).len() == 2 && engine.is_settled()
    });
    look_from(&mut bench, "bottom");
    let at = lifted(&bench, model, DVec3::new(4.0, 2.0, 0.0)).x;
    cut(&mut bench, "x", at);

    let on_gone = on_screen(&ui_mod, lifted(&bench, model, gone));
    bench.harness.hover_at(on_gone);
    settle(&mut bench);
    click(&mut bench, on_gone);
    settle(&mut bench);
    let chosen = &bench.engine().session().supports().spots;
    assert!(
        chosen.is_empty(),
        "a cut away support was picked: {chosen:?}"
    );

    let low = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(-2.0, -2.0, 0.0)));
    let high = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(11.0, 11.0, 0.0)));
    drag(&mut bench, low, high);
    settle(&mut bench);
    let chosen = &bench.engine().session().supports().spots;
    assert_eq!(chosen.len(), 1, "{chosen:?}");

    // Seen from above, the pointer is on the face of the cut: the slope is taken away, and the
    // bottom behind the face does not show.
    add_from(&mut bench, "top");
    let height = lifted(&bench, model, DVec3::new(0.0, 0.0, 2.0)).z;
    cut(&mut bench, "layers", height);
    let over = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(2.0, 2.0, 2.0)));
    bench.harness.hover_at(over);
    settle(&mut bench);
    let ghost = bench.engine().ghost().expect("a ghost was asked for");
    assert!(ghost.edit.is_none(), "{:?}", ghost.edit);
}

/// Whether a text holding `words` is painted.
pub(super) fn painted(bench: &PanelBench, words: &str) -> bool {
    fn holds(shape: &Shape, words: &str) -> bool {
        match shape {
            Shape::Text(text) => text.galley.text().contains(words),
            Shape::Vec(shapes) => shapes.iter().any(|shape| holds(shape, words)),
            _ => false,
        }
    }
    let shapes = &bench.harness.output().shapes;
    shapes.iter().any(|shape| holds(&shape.shape, words))
}

/// Keeps both workers busy until what is returned is dropped, so that no step gets done.
fn hold_workers(bench: &mut PanelBench) -> impl Sized + use<> {
    let held: Vec<_> = (0..2)
        .map(|_| {
            let (release, wait) = mpsc::channel::<()>();
            let task = bench
                .engine()
                .pool()
                .submit(Queue::Interface, "test.hold", move |_| {
                    wait.recv().ok();
                });
            (release, task)
        })
        .collect();
    bench.wait_until("both workers are held", |engine| {
        let workers = engine.pool().stats().workers;
        workers.iter().all(|&work| work == Some("test.hold"))
    });
    held
}

#[test]
fn a_click_while_the_step_runs_says_why_nothing_was_added() {
    let (mut bench, ui_mod, model) = view_of_supports();
    support_under(&mut bench, model, DVec3::new(2.0, 2.0, 0.0));
    add_from(&mut bench, "bottom");
    let at = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(5.0, 3.0, 0.0)));
    let held = hold_workers(&mut bench);
    let document = bench.engine().session().editor().document();
    let step = scene::steps_of(document, model)
        .into_iter()
        .find(|&step| {
            let object = document.object(step);
            object.is_some_and(|step| step.kind().to_string() == scene::SUPPORTS)
        })
        .expect("the model has a Supports step");
    bench.run(
        "step.set",
        &[
            ("step", Value::Ref(Some(step))),
            ("name", Value::Text("lift".to_owned())),
            ("value", Value::mm(8.0)),
        ],
    );
    assert!(bench.engine().evaluator().supports(model, None).is_err());

    bench.harness.hover_at(at);
    bench.harness.step();
    click(&mut bench, at);
    bench.harness.hover_at(at);
    settle(&mut bench);
    assert!(painted(&bench, "This step has no result yet."));

    // The words go when the pointer moves on.
    bench.harness.hover_at(at + eframe::egui::vec2(100.0, 0.0));
    settle(&mut bench);
    assert!(!painted(&bench, "This step has no result yet."));
    drop(held);
    bench.wait_for_steps();
}

#[test]
fn a_click_once_the_step_is_done_is_taken_where_the_pointer_stayed() {
    let (mut bench, ui_mod, model) = view_of_supports();
    add_from(&mut bench, "bottom");
    let at = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(5.0, 3.0, 0.0)));
    let held = hold_workers(&mut bench);
    let add = [
        ("model", Value::Ref(Some(model))),
        ("kind", Value::Text("step.repair".to_owned())),
    ];
    bench.run("step.add", &add);
    assert!(bench.engine().evaluator().supports(model, None).is_err());
    bench.harness.hover_at(at);
    bench.harness.step();
    drop(held);
    bench.wait_for_steps();

    // The button goes down and up with the pointer staying over the view.
    for pressed in [true, false] {
        bench.harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        bench.harness.step();
    }
    frames_until(&mut bench, "the support is made", |engine| {
        tips(engine, model).len() == 1
    });
}

#[test]
fn ctrl_click_takes_a_chosen_support_out_and_adds_another() {
    let (mut bench, ui_mod, model) = view_of_supports();
    let spots = [DVec3::new(2.0, 2.0, 0.0), DVec3::new(6.0, 2.0, 0.0)];
    support_under(&mut bench, model, spots[0]);
    let spot = Value::Spot {
        at: spots[1],
        facing: DVec3::NEG_Z,
        origin: 0,
    };
    bench.run("support.place", &[("spot", spot)]);
    frames_until(&mut bench, "the second support is made", |engine| {
        tips(engine, model).len() == 2 && engine.is_settled()
    });
    look_from(&mut bench, "bottom");
    let [first, second] = spots.map(|spot| on_screen(&ui_mod, lifted(&bench, model, spot)));
    let chosen = |bench: &PanelBench| -> Vec<DVec3> {
        let chosen = &bench.engine().session().supports().spots;
        chosen.iter().map(|spot| spot.at).collect()
    };
    let press = |bench: &mut PanelBench, at: Pos2, command: bool| {
        bench.harness.hover_at(at);
        settle(bench);
        let held = if command {
            Modifiers::COMMAND
        } else {
            Modifiers::NONE
        };
        bench.harness.event(Event::ModifiersChanged(held));
        click(bench, at);
        settle(bench);
    };
    press(&mut bench, first, false);
    assert_eq!(chosen(&bench).len(), 1);
    press(&mut bench, second, true);
    assert_eq!(chosen(&bench).len(), 2);
    press(&mut bench, first, true);
    let left = chosen(&bench);
    assert!(
        left.len() == 1 && left[0].distance(spots[1]) < 1e-6,
        "{left:?}"
    );
}

/// Clicks at `at` until `done`: a pick waits for the mesh blocks.
pub(super) fn click_until(
    bench: &mut PanelBench,
    at: Pos2,
    what: &str,
    done: impl Fn(&Engine) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !done(bench.engine()) {
        assert!(Instant::now() < deadline, "waited too long until {what}");
        bench.harness.drag_at(at);
        bench.harness.step();
        bench.harness.drop_at(at);
        for _ in 0..5 {
            bench.harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// The steps of `model` of the kind `kind`.
pub(super) fn steps_of_kind(engine: &Engine, model: ObjectId, kind: &str) -> Vec<ObjectId> {
    let document = engine.session().editor().document();
    scene::steps_of(document, model)
        .into_iter()
        .filter(|&step| {
            let step = document.object(step);
            step.is_some_and(|step| step.kind().to_string() == kind)
        })
        .collect()
}

/// The setting `id` of the step `step`.
fn setting(engine: &Engine, step: ObjectId, id: &str) -> Option<Value> {
    let document = engine.session().editor().document();
    document.object(step)?.value(&built_in_name(id)).cloned()
}

/// The places of the holes of `model`.
fn holes(engine: &Engine, model: ObjectId) -> Vec<DVec3> {
    let Some(&step) = steps_of_kind(engine, model, scene::HOLES).last() else {
        return Vec::new();
    };
    let Some(Value::Items(items)) = setting(engine, step, "holes") else {
        return Vec::new();
    };
    let spot = |item: &vulcan_graph::Item| match item.values.get(&built_in_name("spot")) {
        Some(&Value::Spot { at, .. }) => Some(at),
        _ => None,
    };
    items.iter().filter_map(spot).collect()
}

/// A hollow tetrahedron with walls of 1 mm in a view with the Drain hole tool.
fn drilling() -> (PanelBench, View3dUiMod, ObjectId) {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    let link = ("model", Value::Ref(Some(model)));
    let kind = ("kind", Value::Text(scene::HOLLOW.to_owned()));
    bench.run("step.add", &[link, kind]);
    let step = steps_of_kind(bench.engine(), model, scene::HOLLOW)[0];
    let wall = [
        ("step", Value::Ref(Some(step))),
        ("name", Value::Text("wall".to_owned())),
        ("value", Value::mm(1.0)),
    ];
    bench.run("step.set", &wall);
    bench.wait_for_steps();
    bench.run(
        "view.tool",
        &[("tool", Value::Choice("drain_hole".to_owned()))],
    );
    (bench, ui_mod, model)
}

/// The place the ghost of a hole is at, once it has a drill.
fn ghost_spot(engine: &Engine) -> Option<DVec3> {
    let ghost = engine.hole_ghost()?;
    ghost.drill.is_some().then_some(ghost.ask.spot.at)
}

/// Two tetrahedra in one view with a graphics device, the second one half in front of the first,
/// which is selected.
fn block_and_peg() -> (PanelBench, View3dUiMod, ObjectId, ObjectId) {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    let block = bench.import();
    let peg = bench.import();
    bench.wait_for_steps();
    let by = placed(&bench, block, DVec3::new(2.0, -3.0, 0.0)) - placed(&bench, peg, DVec3::ZERO);
    let objects = ("objects", Value::RefList(vec![peg]));
    bench.run("object.move", &[objects, ("by", Value::Point3(by))]);
    bench.run("select.set", &[("objects", Value::RefList(vec![block]))]);
    bench.wait_for_steps();
    (bench, ui_mod, block, peg)
}

#[test]
fn a_click_drills_where_the_ghost_was() {
    let (mut bench, ui_mod, model) = drilling();
    let at = on_screen(&ui_mod, placed(&bench, model, DVec3::new(3.0, 0.0, 3.0)));
    bench.harness.hover_at(at);
    frames_until(&mut bench, "the ghost stands", |engine| {
        ghost_spot(engine).is_some()
    });
    let stood = ghost_spot(bench.engine()).unwrap();
    assert!(holes(bench.engine(), model).is_empty());

    click_until(&mut bench, at, "a hole is added", |engine| {
        !holes(engine, model).is_empty()
    });
    let made = holes(bench.engine(), model);
    assert_eq!(made.len(), 1);
    assert!(made[0].distance(stood) < 1e-6, "{stood} {}", made[0]);
}

#[test]
fn a_hole_is_dragged_over_the_surface() {
    let (mut bench, ui_mod, model) = drilling();
    let at = on_screen(&ui_mod, placed(&bench, model, DVec3::new(3.0, 0.0, 3.0)));
    click_until(&mut bench, at, "a hole is added", |engine| {
        !holes(engine, model).is_empty()
    });
    bench.wait_for_steps();
    let start = holes(bench.engine(), model)[0];
    // A drag takes the hole that was under the pointer before the button went down.
    bench.harness.hover_at(at);
    settle(&mut bench);

    let to = on_screen(&ui_mod, placed(&bench, model, DVec3::new(4.0, 0.0, 2.0)));
    bench.harness.drag_at(at);
    bench.harness.step();
    // The pointer never rests: each frame has it at another place.
    for part in 1..=200 {
        bench.harness.hover_at(at.lerp(to, part as f32 / 200.0));
        bench.harness.step();
        std::thread::sleep(Duration::from_millis(2));
    }
    let under_way = holes(bench.engine(), model)[0];
    assert!(under_way.distance(start) > 0.5, "{start} {under_way}");
    bench.harness.drop_at(to);
    frames_until(&mut bench, "the hole has moved", |engine| {
        holes(engine, model)[0].distance(DVec3::new(4.0, 0.0, 2.0)) < 0.01
    });
    settle(&mut bench);
    assert_eq!(holes(bench.engine(), model).len(), 1);

    bench.run("edit.undo", &[]);
    assert_eq!(holes(bench.engine(), model), [start]);
}

#[test]
fn the_cut_tool_makes_and_moves_one_step() {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    bench.wait_for_steps();
    bench.run("view.tool", &[("tool", Value::Choice("cut".to_owned()))]);
    bench.draw();
    bench.harness.get_by_label("Z").click();
    bench.draw();
    let button = bench.harness.get_by_label("Cut now").rect();
    click_until(&mut bench, button.center(), "a cut is made", |engine| {
        !steps_of_kind(engine, model, scene::CUT).is_empty()
    });
    bench.wait_for_steps();
    // The tool is left after a cut; with it on again, the handles move the cut that was made.
    assert_eq!(lock(&ui_mod.shared).tool, Tool::Select);
    pick_tool(&mut bench, "cut");
    let step = steps_of_kind(bench.engine(), model, scene::CUT)[0];
    let at = |bench: &PanelBench| match setting(bench.engine(), step, "at") {
        Some(Value::Point3(at)) => at,
        other => panic!("{other:?}"),
    };
    let start = at(&bench);

    let frame = bench.engine().evaluator().frames().end(model);
    let centre = frame.transform_point3(start);
    let screen = |world| on_screen(&ui_mod, world);
    let millimetre = f64::from(screen(centre + DVec3::X).distance(screen(centre)));
    // The arrow is 90 points long.
    let grab = centre + DVec3::Z * (60.0 / millimetre);
    drag(&mut bench, screen(grab), screen(grab + DVec3::Z * 5.0));
    bench.wait_for_steps();
    let moved = at(&bench);
    assert!(
        moved.abs_diff_eq(start + DVec3::Z * 5.0, 1e-3),
        "{start} {moved}"
    );

    bench.run("edit.undo", &[]);
    assert_eq!(at(&bench), start);
    bench.run("edit.undo", &[]);
    assert!(steps_of_kind(bench.engine(), model, scene::CUT).is_empty());
}

#[test]
fn a_tool_is_drawn_faint_and_can_be_selected() {
    let (mut bench, ui_mod, block, peg) = block_and_peg();
    let link = |model| Value::Ref(Some(model));
    bench.run(
        "shape.subtract",
        &[("model", link(block)), ("with", link(peg))],
    );
    bench.wait_for_steps();
    settle(&mut bench);
    assert_eq!(lock(&ui_mod.shared).faint, [peg]);

    let on_peg = on_screen(&ui_mod, placed(&bench, peg, DVec3::new(3.0, 0.0, 3.0)));
    click_until(&mut bench, on_peg, "the tool is selected", |engine| {
        engine.session().selection().ids() == [peg]
    });
}

#[test]
fn clicking_the_peg_after_subtract_cuts_with_it() {
    let (mut bench, ui_mod, block, peg) = block_and_peg();
    let subtract = Value::Choice("subtract".to_owned());
    bench.run("view.pick_other", &[("do", subtract)]);
    bench.draw();
    assert!(painted(&bench, "Click the model to cut with"));

    let on_peg = on_screen(&ui_mod, placed(&bench, peg, DVec3::new(3.0, 0.0, 3.0)));
    click_until(&mut bench, on_peg, "the peg is subtracted", |engine| {
        !steps_of_kind(engine, block, scene::BOOLEAN).is_empty()
    });
    let step = steps_of_kind(bench.engine(), block, scene::BOOLEAN)[0];
    assert_eq!(
        setting(bench.engine(), step, "with"),
        Some(Value::Ref(Some(peg)))
    );
    assert_eq!(
        setting(bench.engine(), step, "do"),
        Some(Value::Choice("subtract".to_owned()))
    );
    assert!(bench.engine().tools().contains(&peg));
}

#[test]
fn the_wait_for_another_model_ends_with_the_model_it_was_started_for() {
    let (mut bench, ui_mod, block, peg) = block_and_peg();
    // Apart, so that a click on the block meets nothing else.
    let objects = ("objects", Value::RefList(vec![peg]));
    let by = ("by", Value::Point3(DVec3::new(20.0, 0.0, 0.0)));
    bench.run("object.move", &[objects, by]);
    bench.wait_for_steps();
    let subtract = || [("do", Value::Choice("subtract".to_owned()))];
    bench.run("view.pick_other", &subtract());
    bench.draw();
    bench.run("select.set", &[("objects", Value::RefList(vec![peg]))]);
    bench.draw();
    assert!(!painted(&bench, "Click the model to cut with"));

    let on_block = on_screen(&ui_mod, placed(&bench, block, DVec3::new(1.0, 0.0, 6.0)));
    click_until(&mut bench, on_block, "the block is selected", |engine| {
        engine.session().selection().ids() == [block]
    });
    assert!(steps_of_kind(bench.engine(), peg, scene::BOOLEAN).is_empty());

    // In the Support workspace the wait says what the next click does.
    ui_mod.set_in_support(true);
    bench.run("view.pick_other", &subtract());
    bench.draw();
    assert!(painted(&bench, "Click the model to cut with"));
}

#[test]
fn undo_ends_the_wait_for_another_model() {
    let (mut bench, _ui_mod, _, peg) = block_and_peg();
    let objects = ("objects", Value::RefList(vec![peg]));
    let by = ("by", Value::Point3(DVec3::new(20.0, 0.0, 0.0)));
    bench.run("object.move", &[objects, by]);
    bench.wait_for_steps();
    let subtract = Value::Choice("subtract".to_owned());
    bench.run("view.pick_other", &[("do", subtract)]);
    bench.draw();
    assert!(painted(&bench, "Click the model to cut with"));

    bench.run("edit.undo", &[]);
    bench.draw();

    assert!(!painted(&bench, "Click the model to cut with"));
}

#[test]
fn paint_for_a_rule_paints_in_the_support_workspace() {
    let (mut bench, ui_mod, model) = view_of_supports();
    let link = ("model", Value::Ref(Some(model)));
    let kind = ("kind", Value::Text(scene::SUPPORTS.to_owned()));
    bench.run("step.add", &[link, kind]);
    let step = steps_of_kind(bench.engine(), model, scene::SUPPORTS)[0];
    bench.run(
        "select.set",
        &[
            ("objects", Value::RefList(vec![model])),
            ("step", Value::Ref(Some(step))),
        ],
    );
    bench.wait_for_steps();
    pick_tool(&mut bench, "paint");
    settle(&mut bench);
    let from = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(1.0, 0.0, 2.0)));
    let to = on_screen(&ui_mod, lifted(&bench, model, DVec3::new(6.0, 0.0, 2.0)));
    drag(&mut bench, from, to);
    frames_until(&mut bench, "the rule's area is painted", |engine| {
        !items_of(engine, step, "paint").is_empty()
    });
    assert!(steps_of_kind(bench.engine(), model, scene::SKIN).is_empty());

    // A support tool takes the brush's place.
    let select = Value::Choice("select".to_owned());
    bench.run("view.support_tool", &[("tool", select)]);
    assert_eq!(ui_mod.tool(), "select");
}

/// The items of the setting `id` of `object`.
fn items_of(engine: &Engine, object: ObjectId, id: &str) -> Vec<vulcan_graph::Item> {
    match setting(engine, object, id) {
        Some(Value::Items(items)) => items,
        _ => Vec::new(),
    }
}

/// The paint items of the Skin step of `model`, when it has one.
pub(super) fn strokes(engine: &Engine, model: ObjectId) -> Vec<vulcan_graph::Item> {
    let skins = steps_of_kind(engine, model, scene::SKIN);
    skins
        .into_iter()
        .flat_map(|step| items_of(engine, step, "paint"))
        .collect()
}

/// The places of a stroke and the way the surface faces at each.
fn places(item: &vulcan_graph::Item) -> Vec<(DVec3, DVec3)> {
    let Some(Value::List(spots)) = item.values.get(&built_in_name("spots")) else {
        return Vec::new();
    };
    spots
        .iter()
        .map(|spot| match spot {
            &Value::Spot { at, facing, .. } => (at, facing),
            other => panic!("{other:?}"),
        })
        .collect()
}

pub(super) fn pick_tool(bench: &mut PanelBench, tool: &str) {
    bench.run("view.tool", &[("tool", Value::Choice(tool.to_owned()))]);
    bench.draw();
}

/// Drags the brush over the front face of the tetrahedron, 5 mm along X, and waits for the stroke.
pub(super) fn paint_across(bench: &mut PanelBench, ui_mod: &View3dUiMod, model: ObjectId) {
    // Seen from afar, 5 mm are shorter than what tells a drag from a click.
    bench.run("select.set", &[("objects", Value::RefList(vec![model]))]);
    bench.run("view.frame", &[]);
    settle(bench);
    let from = on_screen(ui_mod, placed(bench, model, DVec3::new(1.0, 0.0, 2.0)));
    let to = on_screen(ui_mod, placed(bench, model, DVec3::new(6.0, 0.0, 2.0)));
    drag(bench, from, to);
    settle(bench);
}

#[test]
fn two_clicks_attach_one_model_to_another() {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    let other = bench.import();
    bench.wait_for_steps();
    let objects = ("objects", Value::RefList(vec![other]));
    let by = ("by", Value::Point3(DVec3::new(-20.0, 0.0, 0.0)));
    bench.run("object.move", &[objects, by]);
    bench.wait_for_steps();
    pick_tool(&mut bench, "attach");

    let on_face = DVec3::new(3.0, 0.0, 3.0);
    for of in [model, other] {
        let at = on_screen(&ui_mod, placed(&bench, of, on_face));
        click(&mut bench, at);
        settle(&mut bench);
    }
    bench.wait_for_steps();
    let parent = |bench: &PanelBench| setting(bench.engine(), model, "parent");
    assert_eq!(parent(&bench), Some(Value::Ref(Some(other))));
    let apart = placed(&bench, model, on_face).distance(placed(&bench, other, on_face));
    assert!(apart < 1e-3, "{apart}");

    bench.run("edit.undo", &[]);
    assert!(items_of(bench.engine(), model, "attach").is_empty());
    assert_eq!(parent(&bench), Some(Value::Ref(None)));
}

#[test]
fn a_drag_is_one_stroke() {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    bench.wait_for_steps();
    pick_tool(&mut bench, "paint");
    let skin = Value::Choice("skin".to_owned());
    bench.run("view.paint_target", &[("target", skin)]);
    let erases = |item: &vulcan_graph::Item| item.values.get(&built_in_name("erase")).cloned();

    paint_across(&mut bench, &ui_mod, model);
    let made = strokes(bench.engine(), model);
    assert_eq!(made.len(), 1);
    assert!(places(&made[0]).len() >= 3, "{:?}", places(&made[0]));
    assert_eq!(erases(&made[0]), Some(Value::Bool(false)));
    bench.run("edit.undo", &[]);
    assert!(steps_of_kind(bench.engine(), model, scene::SKIN).is_empty());

    bench
        .harness
        .event(Event::ModifiersChanged(Modifiers::SHIFT));
    paint_across(&mut bench, &ui_mod, model);
    let made = strokes(bench.engine(), model);
    assert_eq!(made.len(), 1);
    assert_eq!(erases(&made[0]), Some(Value::Bool(true)));
}

#[test]
fn painting_the_far_side_needs_a_look_at_it() {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    let objects = ("objects", Value::RefList(vec![model]));
    bench.run("object.scale", &[objects, ("y", Value::number(0.02))]);
    bench.wait_for_steps();
    pick_tool(&mut bench, "paint");
    let skin = Value::Choice("skin".to_owned());
    bench.run("view.paint_target", &[("target", skin)]);

    paint_across(&mut bench, &ui_mod, model);
    let made = strokes(bench.engine(), model);
    assert_eq!(made.len(), 1);
    let (camera, ..) = lock(&ui_mod.shared).drawn.expect("the view is drawn");
    let frame = bench.engine().evaluator().frames().end(model);
    let spots = places(&made[0]);
    assert!(!spots.is_empty());
    for (at, facing) in spots {
        let normal = frame.matrix3.inverse().transpose() * facing;
        let towards = frame.transform_point3(at) - camera.eye;
        assert!(normal.dot(towards) < 0.0, "{at} faces {facing}");
    }
}

/// The fins of `model`, each by the places of its two ends.
fn fin_ends(engine: &Engine, model: ObjectId) -> Vec<[DVec3; 2]> {
    let supports = engine.evaluator().supports(model, None).ok().flatten();
    supports.map_or_else(Vec::new, |supports| {
        let fins = supports.set.fins.iter();
        fins.map(|fin| fin.ends.map(|end| end.at)).collect()
    })
}

/// A place on the flat bottom of the tetrahedron, as a value of a setting.
fn under_it(at: DVec3) -> Value {
    Value::Spot {
        at,
        facing: DVec3::NEG_Z,
        origin: 0,
    }
}

/// The screen place of `at` under `model`, as it is shown once the steps are done.
fn shown_at(bench: &mut PanelBench, ui_mod: &View3dUiMod, model: ObjectId, at: DVec3) -> Pos2 {
    bench.wait_for_steps();
    bench.draw();
    on_screen(ui_mod, lifted(bench, model, at))
}

/// The view from below with the Add tool that puts fins.
fn view_that_draws_fins() -> (PanelBench, View3dUiMod, ObjectId) {
    let (mut bench, ui_mod, model) = view_of_supports();
    lock(&ui_mod.shared).add_shape = vulcan_support::Shape::Fin;
    add_from(&mut bench, "bottom");
    (bench, ui_mod, model)
}

/// Draws a fin on the bottom of the tetrahedron between `ends`, by the command.
fn fin_under(bench: &mut PanelBench, model: ObjectId, ends: [DVec3; 2]) {
    let [first, second] = ends.map(under_it);
    bench.run("support.place_fin", &[("first", first), ("second", second)]);
    frames_until(bench, "the fin is made", |engine| {
        fin_ends(engine, model).len() == 1 && engine.is_settled()
    });
}

/// Whether the ghost is of a fin with a first end, and can stand.
fn second_is_shown(engine: &Engine) -> bool {
    engine.ghost().is_some_and(|ghost| {
        matches!(ghost.ask, GhostAsk::AddFin { first: Some(_), .. }) && ghost.made.is_ok()
    })
}

const FIN: [DVec3; 2] = [DVec3::new(2.0, 2.0, 0.0), DVec3::new(6.0, 2.0, 0.0)];

#[test]
fn two_clicks_draw_the_fin_that_was_shown() {
    let (mut bench, ui_mod, model) = view_that_draws_fins();
    let [from, to] = FIN.map(|end| shown_at(&mut bench, &ui_mod, model, end));
    click(&mut bench, from);
    bench.harness.hover_at(to);
    frames_until(&mut bench, "the fin is shown", second_is_shown);
    let ghost = bench.engine().ghost().unwrap();
    let edit = ghost.edit.as_ref().unwrap();
    let shown = ["first", "second"].map(|end| {
        let spot = edit
            .values
            .get(&built_in_name(end))
            .and_then(Value::as_spot);
        spot.expect("the ghost has both ends").at
    });
    assert!(fin_ends(bench.engine(), model).is_empty());

    click(&mut bench, to);
    frames_until(&mut bench, "the clicks drew no fin", |engine| {
        !fin_ends(engine, model).is_empty()
    });
    bench.wait_for_steps();
    let made = fin_ends(bench.engine(), model);
    assert_eq!(made.len(), 1);
    assert!(made[0][0].distance(shown[0]) < 1e-6, "{made:?} {shown:?}");
    assert!(made[0][1].distance(shown[1]) < 1e-6, "{made:?} {shown:?}");
    bench.run("edit.undo", &[]);
    frames_until(&mut bench, "one undo takes the fin back", |engine| {
        engine.is_settled() && fin_ends(engine, model).is_empty()
    });
    assert!(steps_of_kind(bench.engine(), model, scene::SUPPORTS).is_empty());

    // Press, drag and let go draw the same fin.
    let [from, to] = FIN.map(|end| shown_at(&mut bench, &ui_mod, model, end));
    bench.harness.hover_at(from);
    settle(&mut bench);
    drag(&mut bench, from, to);
    frames_until(&mut bench, "the drag drew no fin", |engine| {
        !fin_ends(engine, model).is_empty()
    });
    let dragged = fin_ends(bench.engine(), model);
    assert_eq!(dragged.len(), 1);
    for (dragged, clicked) in dragged[0].iter().zip(made[0]) {
        assert!(dragged.distance(clicked) < 1e-3, "{dragged} {clicked}");
    }
}

#[test]
fn escape_takes_the_first_click_back() {
    let (mut bench, ui_mod, model) = view_that_draws_fins();
    let places = [FIN[0], DVec3::new(5.0, 2.0, 0.0)];
    let [from, to] = places.map(|end| shown_at(&mut bench, &ui_mod, model, end));
    assert!(painted(&bench, "Click where the fin begins"));
    // A tip that waits for its new place takes the next click, so the bar names no fin.
    let tip = RePlace {
        project: bench.engine().session().project(),
        step: model,
        item: 1,
        on_support: false,
        fin_end: false,
    };
    ask_re_place(&bench.harness.ctx, Some(tip));
    settle(&mut bench);
    assert!(!painted(&bench, "Click where the fin begins"));
    ask_re_place(&bench.harness.ctx, None);
    settle(&mut bench);
    click(&mut bench, from);
    settle(&mut bench);
    assert!(painted(&bench, "Click where it ends"));

    bench.harness.key_press(Key::Escape);
    settle(&mut bench);
    assert!(painted(&bench, "Click where the fin begins"));
    assert_eq!(ui_mod.support_tool(), "add");

    // The next click is the first again, so it draws nothing.
    click(&mut bench, to);
    settle(&mut bench);
    assert!(fin_ends(bench.engine(), model).is_empty());
    assert!(painted(&bench, "Click where it ends"));

    for _ in 0..2 {
        bench.harness.key_press(Key::Escape);
        settle(&mut bench);
    }
    assert_eq!(ui_mod.support_tool(), "select");
}

#[test]
fn the_click_that_answers_re_place_of_a_fin_end_moves_it_with_any_shape() {
    let (mut bench, ui_mod, model) = view_of_supports();
    fin_under(&mut bench, model, FIN);
    add_from(&mut bench, "bottom");
    let step = steps_of_kind(bench.engine(), model, scene::EDIT_SUPPORTS)[0];
    let wanted = RePlace {
        project: bench.engine().session().project(),
        step,
        item: 1,
        on_support: false,
        fin_end: true,
    };
    ask_re_place(&bench.harness.ctx, Some(wanted));
    let goal = DVec3::new(2.0, 4.0, 0.0);
    let at = shown_at(&mut bench, &ui_mod, model, goal);
    bench.harness.hover_at(at);
    settle(&mut bench);
    assert!(painted(&bench, "Click the new place of the fin's end"));

    click(&mut bench, at);
    frames_until(&mut bench, "the click moved no end", |engine| {
        let fins = fin_ends(engine, model);
        fins.iter().any(|ends| ends[0].distance(goal) < 0.1)
    });
    bench.wait_for_steps();
    assert!(tips(bench.engine(), model).is_empty());
}

#[test]
fn an_end_is_dragged_and_the_other_stays() {
    let (mut bench, ui_mod, model) = view_of_supports();
    fin_under(&mut bench, model, FIN);
    look_from(&mut bench, "bottom");
    let ends = FIN.map(under_it).to_vec();
    bench.run("support.select", &[("fins", Value::List(ends))]);
    let goal = DVec3::new(5.0, 4.0, 0.0);
    let from = shown_at(&mut bench, &ui_mod, model, FIN[1]);
    let to = shown_at(&mut bench, &ui_mod, model, goal);
    bench.harness.hover_at(from);
    settle(&mut bench);

    drag(&mut bench, from, to);
    frames_until(&mut bench, "the drag moved nothing", |engine| {
        let fins = fin_ends(engine, model);
        fins.iter().any(|ends| ends[1].distance(FIN[1]) > 1.0)
    });
    bench.wait_for_steps();
    let moved = fin_ends(bench.engine(), model);
    assert_eq!(moved.len(), 1);
    assert!(moved[0][0].distance(FIN[0]) < 1e-6, "{moved:?}");
    assert!(moved[0][1].distance(goal) < 0.1, "{moved:?}");
    bench.run("edit.undo", &[]);
    frames_until(&mut bench, "one undo takes the drag back", |engine| {
        let fins = fin_ends(engine, model);
        fins.len() == 1 && fins[0][1].distance(FIN[1]) < 1e-6
    });
}

#[test]
fn a_box_takes_fins_and_supports() {
    let (mut bench, ui_mod, model) = view_of_supports();
    fin_under(&mut bench, model, FIN);
    let tip = under_it(DVec3::new(2.0, 6.0, 0.0));
    bench.run("support.place", &[("spot", tip)]);
    frames_until(&mut bench, "the support is made", |engine| {
        tips(engine, model).len() == 1 && engine.is_settled()
    });
    bench.run("support.select", &[]);
    // From above the model hides both.
    look_from(&mut bench, "top");
    let low = shown_at(&mut bench, &ui_mod, model, DVec3::new(-2.0, -2.0, 0.0));
    let high = shown_at(&mut bench, &ui_mod, model, DVec3::new(11.0, 11.0, 0.0));

    drag(&mut bench, low, high);
    settle(&mut bench);
    let chosen = bench.engine().session().supports();
    assert_eq!(
        (chosen.spots.len(), chosen.fins.len()),
        (1, 1),
        "{chosen:?}"
    );
}

#[test]
fn shift_x_switches_glass_on_and_off() {
    let (mut bench, ui_mod) = view_with_commands();
    let chord = KeyChord::parse("Shift+X").unwrap();
    let keymap = bench.engine().session().keymap();
    let action = keymap.lookup(&chord, None, Some("prepare")).cloned();
    let Some(Action::Command(command)) = action else {
        panic!("Shift+X runs a command");
    };
    for look in [Look::Xray, Look::Solid] {
        bench.run(&command.to_string(), &[]);
        assert_eq!(lock(&ui_mod.shared).look(), look);
    }
}

#[test]
fn each_workspace_keeps_its_look() {
    let (mut bench, ui_mod) = view_with_commands();
    let held = |ui_mod: &View3dUiMod| {
        let shared = lock(&ui_mod.shared);
        (shared.look(), shared.show().issues)
    };
    let choose = |bench: &mut PanelBench, look: &str| {
        bench.run("view.look", &[("look", Value::Choice(look.to_owned()))]);
    };
    assert_eq!(held(&ui_mod), (Look::Solid, false));
    choose(&mut bench, "wire");

    ui_mod.set_in_support(true);
    assert_eq!(held(&ui_mod), (Look::Solid, true));
    choose(&mut bench, "xray");

    ui_mod.set_in_support(false);
    ui_mod.set_in_preview(true);
    assert_eq!(held(&ui_mod), (Look::Solid, true));

    ui_mod.set_in_preview(false);
    assert_eq!(held(&ui_mod), (Look::Wire, false));
    ui_mod.set_in_support(true);
    assert_eq!(held(&ui_mod), (Look::Xray, true));
}

/// A panel that asks for the colours by layer of the first plate and keeps the answer.
struct LayerProbe {
    ui_mod: View3dUiMod,
    table: Arc<Mutex<Option<Arc<LayerColours>>>>,
}

impl PanelView for LayerProbe {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let kind = KindId::parse(scene::PLATE).unwrap();
        let document = cx.session().editor().document();
        let plate = document.objects_of_kind(&kind).next().unwrap().id();
        *lock(&self.table) = layer_colours(&lock(&self.ui_mod.shared), ui.ctx(), cx, plate);
    }
}

#[test]
fn zones_follow_the_resin() {
    let ui_mod = View3dUiMod::default();
    let table = Arc::default();
    let probe = LayerProbe {
        ui_mod: ui_mod.clone(),
        table: Arc::clone(&table),
    };
    let mods: Vec<Box<dyn Mod>> = vec![Box::new(ui_mod)];
    let mut bench = PanelBench::with_mods(Box::new(probe), mods);
    bench.pick_resin();
    let step = Value::Ref(Some(bench.first_of(scene::SLICE)));
    for (setting, layers) in [("bottom_layers", 5), ("transition_layers", 3)] {
        let values = [
            ("step", step.clone()),
            ("name", Value::Text(setting.to_owned())),
            ("value", Value::Int(layers)),
        ];
        bench.run("step.set", &values);
    }
    bench.run(
        "view.colours",
        &[("colours", Value::Choice("zones".to_owned()))],
    );

    let table = lock(&table).clone().expect("zones have colours");
    let bottom = stock(Base::Dark, Role::Bottom).to_array();
    let transition = stock(Base::Dark, Role::Transition).to_array();
    assert_eq!(table.colours[..5], [bottom; 5]);
    assert_eq!(table.colours[5..8], [transition; 3]);
    assert_eq!(table.colours[8][3], 0);
    assert_eq!(table.layer_mm, 0.05);
}

#[test]
fn a_tool_ray_passes_what_the_slab_hides() {
    // Level sheets 10, 20 and 30 mm up.
    let corners = [(-5.0, -5.0), (5.0, -5.0), (5.0, 5.0), (-5.0, 5.0)];
    let vertices = [10.0, 20.0, 30.0]
        .iter()
        .flat_map(|&z| corners.map(|(x, y)| Vec3::new(x, y, z)))
        .collect();
    let faces = [0, 4, 8]
        .iter()
        .flat_map(|&at| [[at, at + 1, at + 2], [at, at + 2, at + 3]])
        .collect();
    let targets = vec![Target {
        model: ObjectId::from_raw(1).unwrap(),
        mesh: Arc::new(Mesh::new(vertices, faces)),
        placement: DAffine3::IDENTITY,
    }];
    // The view keeps what lies between 15 and 25 mm up.
    let slab = CutPlane {
        normal: DVec3::Z,
        at: DVec3::new(0.0, 0.0, 25.0),
        slab_mm: Some(10.0),
        ghost: false,
        of: None,
    };
    let task = Pool::new(PoolConfig::default()).submit(Queue::LivePreview, "cast", move |task| {
        let surfaces = SurfaceCache::default();
        let up = (DVec3::new(0.0, 0.0, -100.0), DVec3::Z);
        cast(&targets, up, Some(slab), &surfaces, task).map(|met| met.at.z)
    });
    let TaskEnd::Done(Some(height)) = task.wait() else {
        panic!("the ray met nothing");
    };
    assert!((height - 20.0).abs() < 1e-3, "{height}");
}

/// The fills of the first Fill hollow step of the project.
struct FillList;

impl PanelView for FillList {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let kind = KindId::parse(scene::FILL).unwrap();
        let document = cx.session().editor().document();
        let step = document.objects_of_kind(&kind).next().map(|step| step.id());
        if let Some(step) = step {
            crate::shape::fills::list(ui, cx, step);
        }
    }
}

/// A menu button of the bar, its hover text, and its entries with theirs.
type Menu = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// `help`, with the keys in the brackets at its end written as this platform writes them.
fn with_keys(help: &str) -> String {
    let ends = help
        .strip_suffix(')')
        .and_then(|help| help.rsplit_once(" ("));
    match ends.map(|(words, keys)| (words, KeyChord::parse(keys))) {
        Some((words, Ok(keys))) => format!("{words} ({})", keys.label(Platform::current())),
        _ => help.to_owned(),
    }
}

/// Points at the control named `name` and finds `help` shown beside it.
fn hover_shows(bench: &mut PanelBench, name: &str, help: &str) {
    bench.harness.get_by_label(name).hover();
    bench.draw();
    assert!(
        bench.harness.query_by_label(help).is_some(),
        "{name}: {help}"
    );
}

#[test]
fn every_control_added_for_looks_and_issues_says_what_it_does() {
    let choice = |name: &str| Value::Choice(name.to_owned());

    let (mut bench, _ui_mod) = view_with_commands();
    bench.import();
    bench.run("view.section", &[]);
    bench.run("view.section", &[("slab", choice("on"))]);
    for (name, help) in [
        ("Flip", "Keeps the other side of the cut."),
        ("Slab", "Shows only a slice of the models at the cut."),
        ("Thickness", "How thick the slice is."),
    ] {
        hover_shows(&mut bench, name, help);
    }
    let menus: [Menu; 3] = [
        (
            "Look",
            "How the models are drawn: solid, see-through or only their edges. Also switches between the models and the sliced layers.",
            &[
                (
                    "Solid",
                    "Shaded surfaces that hide what is behind them. (Shift+S)",
                ),
                (
                    "X-ray",
                    "See-through surfaces, so that what is inside shows. Shift+X switches it.",
                ),
                ("Wireframe", "Only the edges of the triangles. (Shift+W)"),
            ],
        ),
        (
            "Colours",
            "What the colours on the models show: their own colour, faces that may need supports, how hard layers pull and more.",
            &[
                ("Model", "Each model in its own colour. (Shift+O)"),
                (
                    "Overhang",
                    "Marks faces that look down, the flatter ones more strongly. They may need supports. (Shift+H)",
                ),
                (
                    "Exposure zones",
                    "Marks the bottom layers and the transition layers after them. \
                     Needs a printer and a resin. (Shift+Z)",
                ),
                (
                    "Plate contact",
                    "Whether the print will stay on the build plate: the more of it that lies on the plate, the better. Needs a printer and a resin. (Shift+C)",
                ),
            ],
        ),
        (
            "Show",
            "What shows besides the models, and the light on them.",
            &[
                ("Issues", "Shows the issues on the models."),
                ("Size box", "A box round the model with its sizes."),
                (
                    "Balance",
                    "Shows where the weight falls. Stable: the weight is over the part that sticks to the plate. Likely to tip: it is beside it, so widen the foot or add supports.",
                ),
                ("Cut part", "Draws what is cut away faintly."),
                ("Light", "Where the light comes from."),
                ("Headlight", "Lit from where you look."),
                (
                    "Studio",
                    "Lit from the upper left front and weakly from behind.",
                ),
                ("Flat", "No shading: every face shows its colour as it is."),
            ],
        ),
    ];
    for (menu, help, entries) in menus {
        hover_shows(&mut bench, menu, help);
        bench.harness.get_by_label(menu).click();
        bench.draw();
        for &(name, help) in entries {
            hover_shows(&mut bench, name, &with_keys(help));
        }
        bench.harness.key_press(egui::Key::Escape);
        bench.draw();
    }

    let mut bench = PanelBench::new(Box::<IssuesPanel>::default());
    bench.pick_resin();
    bench.import_boxes(&CUP);
    bench.wait_until("the model is checked", |engine| {
        !engine.issues(plate_of(engine.session())).issues.is_empty()
    });
    bench.run("issue.next", &[]);
    let key = bench.engine().session().issue().unwrap().to_owned();
    bench.run("issue.hide", &[("key", Value::Text(key))]);
    for (name, help) in [
        (
            "Kind: All",
            "Shows only one kind of issue. Previous and next go through what is shown.",
        ),
        (
            "Sort: Layer",
            "The order of the list, which previous and next follow.",
        ),
        ("Show all", "Brings back every hidden issue."),
    ] {
        hover_shows(&mut bench, name, help);
    }

    let mut bench = PanelBench::without_printer(Box::<IssuesPanel>::default());
    let help = "The checks need to know your printer. Opens the list of printers.";
    hover_shows(&mut bench, "Choose printer", help);

    let mut bench = PanelBench::new(Box::new(FillList));
    // A box with a closed hollow, whose walls face inwards.
    let model = bench.import_boxes(&[
        [[0.0, 0.0, 0.0], [20.0, 20.0, 20.0]],
        [[18.0, 2.0, 2.0], [2.0, 18.0, 18.0]],
    ]);
    let middle = bench.engine().world_box(model).unwrap().centre();
    let fill = [
        ("model", Value::Ref(Some(model))),
        ("at", Value::Point3(middle)),
        ("height", Value::mm(4.0)),
    ];
    bench.run("shape.fill_hollow", &fill);
    bench.wait_until("the hollow is filled", |engine| {
        let kind = KindId::parse(scene::FILL).unwrap();
        let document = engine.session().editor().document();
        engine.is_settled() && document.objects_of_kind(&kind).next().is_some()
    });
    for (name, help) in [
        ("Fill 1", "Chooses this fill, which Delete then takes out."),
        ("Fill 1 on", "Switches this fill on or off."),
        ("Remove fill 1", "Takes this fill out of the step."),
    ] {
        hover_shows(&mut bench, name, help);
    }
}

/// Turns on what `what` names in the Show menu.
fn show(bench: &mut PanelBench, what: &str) {
    let values = [
        ("what", Value::Choice(what.to_owned())),
        ("on", Value::Bool(true)),
    ];
    bench.run("view.show", &values);
}

#[test]
fn the_sizes_are_those_of_the_turned_model() {
    let (mut bench, _ui_mod) = view_with_commands();
    bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 20.0, 30.0]]]);
    let eighth = DVec3::new(0.0, 0.0, FRAC_PI_2 / 2.0);
    bench.run("object.turn", &[("by", Value::Rotation(eighth))]);
    bench.wait_for_steps();
    show(&mut bench, "box");

    // Turned by 45 degrees, both level sides are (10 + 20) / sqrt(2) long.
    assert!(painted(&bench, "21.21 mm"));
    assert!(painted(&bench, "30.00 mm"));
    assert!(!painted(&bench, "10.00 mm") && !painted(&bench, "20.00 mm"));
}

/// How many lines of `colour` are painted.
fn lines_of(bench: &PanelBench, colour: Color32) -> usize {
    fn count(shape: &Shape, colour: Color32) -> usize {
        match shape {
            Shape::LineSegment { stroke, .. } => usize::from(stroke.color == colour),
            Shape::Vec(shapes) => shapes.iter().map(|shape| count(shape, colour)).sum(),
            _ => 0,
        }
    }
    let shapes = &bench.harness.output().shapes;
    shapes.iter().map(|shape| count(&shape.shape, colour)).sum()
}

#[test]
fn an_unstable_plate_is_red() {
    let (mut bench, _ui_mod) = view_with_commands();
    // A foot 4 mm wide under an arm that reaches 36 mm to one side.
    bench.import_boxes(&[
        [[0.0, 0.0, 0.0], [4.0, 10.0, 20.0]],
        [[4.0, 0.0, 10.0], [40.0, 10.0, 20.0]],
    ]);
    show(&mut bench, "balance");
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the model is weighed", |engine| {
        engine.balance(plate).is_some()
    });

    assert!(lines_of(&bench, stock(Base::Dark, Role::Unstable)) > 0);
    assert_eq!(lines_of(&bench, stock(Base::Dark, Role::Stable)), 0);
}

#[test]
fn balance_says_its_verdict_and_the_contact_area() {
    let (mut bench, _ui_mod) = view_with_commands();
    bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 5.0]]]);
    bench.pick_resin();
    show(&mut bench, "balance");
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the model is weighed", |engine| {
        engine.balance(plate).is_some()
    });
    bench.draw();
    bench.harness.get_by_label("Stable");

    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    bench.draw();
    bench.harness.get_by_label("Stable, 100 mm\u{b2} on plate");

    // The area is that of the slice, which an edit leaves behind.
    let step = Value::Ref(Some(bench.first_of(scene::SLICE)));
    let height = [
        ("step", step),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &height);
    bench.draw();
    bench
        .harness
        .get_by_label("Stable, 100 mm\u{b2} on plate, old");
}

#[test]
fn the_cut_part_needs_a_cut() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    let greyed = |bench: &mut PanelBench| {
        bench.harness.get_by_label("Show").click();
        bench.draw();
        let entry = bench.harness.get_by_label("Cut part");
        entry.accesskit_node().is_disabled()
    };
    assert!(greyed(&mut bench));
    hover_shows(&mut bench, "Cut part", "Turn on Cross-section first.");
    bench.harness.key_press(Key::Escape);
    bench.draw();

    bench.run("view.section", &[]);
    assert!(!greyed(&mut bench));
    show(&mut bench, "cut_part");
    let ghost = lock(&ui_mod.shared).drawn.and_then(|(_, _, cut)| cut);
    assert!(ghost.is_some_and(|cut| cut.ghost));
}

/// Where the view drawn last looks from, seen from what it looks at.
fn looking_from(ui_mod: &View3dUiMod) -> (DVec3, Projection) {
    let (camera, ..) = lock(&ui_mod.shared).drawn.expect("the view was drawn");
    ((camera.eye - camera.target).normalize(), camera.projection)
}

#[test]
fn two_clicks_measure_a_known_edge() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    let model = bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 20.0, 5.0]]]);
    bench.wait_for_steps();
    bench.run("view.measure", &[]);
    look_from(&mut bench, "top");
    until_drawn(&mut bench);

    // Two places 9.8 mm apart, just inside an edge of the top face.
    for x in [0.1, 9.9] {
        let at = on_screen(&ui_mod, placed(&bench, model, DVec3::new(x, 0.1, 5.0)));
        click(&mut bench, at);
        settle(&mut bench);
    }
    let measured = lock(&ui_mod.shared).measure;
    let (first, second) = (measured.first.unwrap(), measured.second.unwrap());
    let parts = (second - first).abs();
    assert!(parts.abs_diff_eq(DVec3::new(9.8, 0.0, 0.0), 0.1), "{parts}");

    bench.harness.key_press(egui::Key::Escape);
    bench.draw();
    assert_eq!(lock(&ui_mod.shared).tool, Tool::Measure);
    assert_eq!(lock(&ui_mod.shared).measure.first, None);
    bench.harness.key_press(egui::Key::Escape);
    bench.draw();
    assert_eq!(lock(&ui_mod.shared).tool, Tool::Select);

    // A program is told the distance it measures.
    let from = ("from", Value::Point3(DVec3::ZERO));
    let to = ("to", Value::Point3(DVec3::new(3.0, 4.0, 12.0)));
    bench.run("view.measure_between", &[from, to]);
    let registry = bench.engine().session().registry();
    let said = bench.engine().session().said();
    let said: Vec<String> = said.iter().map(|said| registry.text(said)).collect();
    assert_eq!(said, ["13.00 mm (across 3.00, deep 4.00, up 12.00)"]);
}

#[test]
fn play_stops_at_the_top_layer() {
    let (mut bench, _ui_mod) = view_of_layers();
    let plate = bench.first_of(scene::PLATE);
    let top = bench.engine().slice(plate).layers - 1;
    let layer = |bench: &PanelBench| bench.engine().session().view_state().layer;
    bench.run("view.layer", &[("layer", Value::Int(0))]);
    bench.run("view.play", &[("speed", Value::Choice("x50".to_owned()))]);
    assert_eq!(layer(&bench), 0, "a speed alone starts nothing");

    bench.run("view.play", &[("on", Value::Choice("on".to_owned()))]);
    for _ in 0..40 {
        bench.harness.step();
    }
    assert_eq!(layer(&bench), top);
    // The play has ended, so the slider is free again.
    bench.run("view.layer", &[("layer", Value::Int(1))]);
    bench.harness.step();
    bench.harness.step();
    assert_eq!(layer(&bench), 1);
}

#[test]
fn a_face_of_the_cube_sets_the_side() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    let from = Value::Point3(DVec3::new(1.0, -1.0, 1.0));
    bench.run("view.look_from", &[("from", from)]);
    let (camera, rect, _) = lock(&ui_mod.shared).drawn.unwrap();
    let top = super::cube::face_at(&camera, rect, DVec3::Z).expect("the top face shows");

    click(&mut bench, top);
    settle(&mut bench);

    let (eye, projection) = looking_from(&ui_mod);
    assert!(eye.abs_diff_eq(DVec3::Z, 1e-6), "{eye}");
    // A side view, not the free camera turned there.
    assert!(matches!(projection, Projection::Orthographic { .. }));
}

#[test]
fn a_click_goes_to_the_layer_at_that_height_in_preview_only() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    let model = bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 20.0, 5.0]]]);
    bench.pick_resin();
    ui_mod.set_in_preview(true);
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the layers are counted", |engine| {
        engine.slice(plate).layers > 0
    });
    bench.run("view.layer", &[("layer", Value::Int(10))]);
    look_from(&mut bench, "front");
    until_drawn(&mut bench);

    // Before anything is sliced there is no layer to go to, so the click chooses the model.
    let at = on_screen(&ui_mod, placed(&bench, model, DVec3::new(5.0, 0.0, 0.28)));
    bench.run("select.set", &[("objects", Value::RefList(Vec::new()))]);
    click(&mut bench, at);
    settle(&mut bench);
    assert_eq!(bench.engine().session().selection().ids(), [model]);
    assert_eq!(bench.engine().session().view_state().layer, 10);

    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    bench.draw();
    click(&mut bench, at);
    settle(&mut bench);

    // With layers of 0.05 mm, the height 0.28 mm is in the sixth.
    assert_eq!(bench.engine().session().view_state().layer, 5);

    ui_mod.set_in_preview(false);
    bench.run("view.layer", &[("layer", Value::Int(10))]);
    settle(&mut bench);
    click(&mut bench, at);
    settle(&mut bench);
    assert_eq!(bench.engine().session().view_state().layer, 10);
}

#[test]
fn a_saved_picture_can_be_read_back() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    let folder = scratch_dir();
    let path = folder.join("view.png");
    bench.run("view.save_picture", &[("path", Value::Path(path.clone()))]);

    // The bench draws no window, so the test answers the request for its picture: red where
    // the view is, blue around it.
    let view = lock(&ui_mod.shared).drawn.unwrap().1;
    let mut window = egui::ColorImage::filled([700, 700], egui::Color32::BLUE);
    for y in view.top() as usize..view.bottom() as usize {
        for x in view.left() as usize..view.right() as usize {
            window[(x, y)] = egui::Color32::RED;
        }
    }
    let window = Arc::new(window);
    for _ in 0..10 {
        bench.harness.step();
        let output = bench.harness.output().viewport_output.values();
        let commands: Vec<_> = output
            .flat_map(|viewport| viewport.commands.clone())
            .collect();
        for command in commands {
            if let egui::ViewportCommand::Screenshot(callback) = command {
                callback.complete(Arc::clone(&window));
            }
        }
    }
    bench.wait_until("the picture is written", |_| path.exists());

    let bytes = std::fs::read(&path).unwrap();
    let picture = eframe::icon_data::from_png_bytes(&bytes).expect("a picture");
    let size = [picture.width as f32, picture.height as f32];
    assert_eq!(size, [view.width(), view.height()]);
    assert!(
        picture
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [255, 0, 0, 255])
    );
}
