// SPDX-License-Identifier: AGPL-3.0-only
use glam::DVec3;
use vulcan_cmd::Value;
use vulcan_graph::scene;

use super::super::tests::{
    click_until, on_screen, painted, placed, settle, steps_of_kind, view_with_commands,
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
