// SPDX-License-Identifier: AGPL-3.0-only

use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use glam::DVec3;
use vulcan_graph::scene;

use super::super::View3dUiMod;
use super::super::tests::{
    drag, on_screen, paint_across, painted, pick_tool, placed, steps_of_kind, view_with_commands,
};
use crate::fixtures::PanelBench;
use vulcan_cmd::Value;
use vulcan_graph::ObjectId;

/// The number of steps of `model`.
fn steps(bench: &PanelBench, model: ObjectId) -> usize {
    let document = bench.engine().session().editor().document();
    scene::steps_of(document, model).len()
}

#[test]
fn paint_waits_for_its_target() {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    bench.wait_for_steps();
    pick_tool(&mut bench, "paint");
    let steps_before = steps(&bench, model);

    paint_across(&mut bench, &ui_mod, model);
    let steps_after = steps(&bench, model);
    assert_eq!(steps_before, steps_after);

    bench.run(
        "view.paint_target",
        &[("target", Value::Choice("skin".to_owned()))],
    );
    paint_across(&mut bench, &ui_mod, model);
    assert_eq!(steps(&bench, model), steps_before + 1);
    assert_eq!(steps_of_kind(bench.engine(), model, scene::SKIN).len(), 1);
}

/// The Paint tool with the skin chosen while the first of two models beside each other is
/// selected.
fn skin_chosen_for_one_of_two() -> (PanelBench, View3dUiMod, [ObjectId; 2]) {
    let (mut bench, ui_mod) = view_with_commands();
    let models = [bench.import(), bench.import()];
    let second = Value::RefList(vec![models[1]]);
    let by = Value::Point3(DVec3::new(15.0, 0.0, 0.0));
    bench.run("object.move", &[("objects", second), ("by", by)]);
    bench.wait_for_steps();
    let first = Value::RefList(vec![models[0]]);
    bench.run("select.set", &[("objects", first)]);
    pick_tool(&mut bench, "paint");
    let skin = Value::Choice("skin".to_owned());
    bench.run("view.paint_target", &[("target", skin)]);
    bench.draw();
    (bench, ui_mod, models)
}

#[test]
fn a_choice_does_not_come_over_from_another_model() {
    let (mut bench, ui_mod, [first, second]) = skin_chosen_for_one_of_two();
    let from = on_screen(&ui_mod, placed(&bench, second, DVec3::new(1.0, 0.0, 2.0)));
    let to = on_screen(&ui_mod, placed(&bench, second, DVec3::new(4.0, 0.0, 2.0)));
    let before = [steps(&bench, first), steps(&bench, second)];

    drag(&mut bench, from, to);
    // A worker finds what the stroke met, and the answer tells what is missing.
    let deadline = Instant::now() + Duration::from_secs(300);
    while !painted(&bench, "Choose what to paint.") {
        assert!(Instant::now() < deadline, "the stroke was never answered");
        bench.harness.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!([steps(&bench, first), steps(&bench, second)], before);
}

#[test]
fn a_choice_does_not_come_over_from_another_workspace() {
    let (mut bench, ui_mod, [first, _]) = skin_chosen_for_one_of_two();
    ui_mod.set_in_support(true);
    bench.draw();
    ui_mod.set_in_support(false);
    pick_tool(&mut bench, "paint");
    let before = steps(&bench, first);

    paint_across(&mut bench, &ui_mod, first);
    assert_eq!(steps(&bench, first), before);
    assert!(painted(&bench, "Choose what to paint."));
}

#[test]
fn escape_takes_a_dragged_brush_width_back() {
    let (mut bench, _ui_mod) = view_with_commands();
    bench.import();
    bench.wait_for_steps();
    pick_tool(&mut bench, "paint");
    let width = |bench: &PanelBench| {
        let field = bench.harness.get_by_role(Role::SpinButton);
        field.accesskit_node().numeric_value()
    };
    let before = width(&bench);
    let at = bench.harness.get_by_role(Role::SpinButton).rect().center();
    bench.harness.drag_at(at);
    bench.harness.step();
    bench.harness.hover_at(at + vec2(40.0, 0.0));
    bench.harness.step();
    bench.harness.step();
    assert_ne!(width(&bench), before);

    bench.harness.key_press(Key::Escape);
    bench.harness.step();
    bench.harness.drop_at(at + vec2(40.0, 0.0));
    bench.draw();
    assert_eq!(width(&bench), before);
}
