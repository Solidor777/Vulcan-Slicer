// SPDX-License-Identifier: AGPL-3.0-only
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_graph::scene;

use super::super::tests::{pick_tool, view_with_commands};

#[test]
fn the_view_controls_stand_still_when_the_tool_changes() {
    let (mut bench, _ui_mod) = view_with_commands();
    bench.import();
    bench.wait_for_steps();
    let mut look_with = |tool: &str| {
        pick_tool(&mut bench, tool);
        bench.harness.get_by_label("Look").rect()
    };
    let select = look_with("select");
    assert_eq!(look_with("cut"), select);
    assert_eq!(look_with("paint"), select);
}

#[test]
fn a_typed_size_scales_the_model() {
    let (mut bench, _ui_mod) = view_with_commands();
    let model = bench.import_boxes(&[[[0.0; 3], [20.0; 3]]]);
    bench.wait_for_steps();
    pick_tool(&mut bench, "scale");
    let width = |bench: &crate::fixtures::PanelBench| {
        let field = bench
            .harness
            .get_by_role_and_label(eframe::egui::accesskit::Role::SpinButton, "Width");
        field.accesskit_node().numeric_value()
    };
    assert_eq!(width(&bench), Some(20.0));

    bench
        .harness
        .get_by_role_and_label(eframe::egui::accesskit::Role::SpinButton, "Width")
        .click();
    bench.draw();
    bench
        .harness
        .event(eframe::egui::Event::Text("30".to_owned()));
    bench.draw();
    bench.harness.key_press(eframe::egui::Key::Enter);
    bench.draw();
    bench.wait_for_steps();

    let size = bench.engine().world_box(model).unwrap().size();
    assert!(size.abs_diff_eq(glam::DVec3::splat(30.0), 1e-6), "{size}");
    assert!(!scene::steps_of(bench.engine().session().editor().document(), model).is_empty());
}
