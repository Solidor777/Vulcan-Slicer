// SPDX-License-Identifier: AGPL-3.0-only
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use glam::DVec3;
use vulcan_cmd::Value;
use vulcan_graph::scene;

use super::super::tests::{
    click_until, on_screen, painted, pick_tool, placed, settle, steps_of_kind, view_with_commands,
};

#[test]
fn a_hole_on_a_solid_model_is_marked() {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    bench.wait_for_steps();
    bench.run(
        "view.tool",
        &[("tool", Value::Choice("drain_hole".to_owned()))],
    );
    let at = on_screen(&ui_mod, placed(&bench, model, DVec3::new(3.0, 0.0, 3.0)));
    click_until(&mut bench, at, "a hole is added", |engine| {
        !steps_of_kind(engine, model, scene::HOLES).is_empty()
    });
    bench.wait_for_steps();

    bench.harness.hover_at(at);
    settle(&mut bench);
    assert!(painted(&bench, "Nothing hollow here yet."));
}

#[test]
fn the_width_of_a_hole_shows_before_a_model_is_chosen() {
    let (mut bench, _ui_mod) = view_with_commands();
    bench.import();
    bench.wait_for_steps();
    bench.run("select.set", &[("objects", Value::RefList(Vec::new()))]);
    pick_tool(&mut bench, "drain_hole");

    bench
        .harness
        .get_by_role_and_label(Role::SpinButton, "Width");
    assert!(!painted(&bench, "Choose a model first."));
}
