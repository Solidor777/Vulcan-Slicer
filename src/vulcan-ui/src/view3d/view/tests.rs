// SPDX-License-Identifier: AGPL-3.0-only
use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Pos2, vec2};
use egui_kittest::kittest::Queryable;
use glam::DVec3;
use vulcan_cmd::Value;
use vulcan_graph::ObjectId;

use super::super::tests::{pick_tool, view_with_commands};
use super::super::{Tool, View3dUiMod, lock};
use crate::fixtures::PanelBench;

#[test]
fn escape_leaves_each_tool_step_by_step() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    bench.wait_for_steps();
    let pick = |id: &str| [("tool", Value::Choice(id.to_owned()))];
    let tool = || lock(&ui_mod.shared).tool;
    let cut = || lock(&ui_mod.shared).drawn.expect("a view is drawn").2;
    for (_, id, ..) in Tool::ALL {
        bench.run("view.tool", &pick(id));
        for _ in 0..2 {
            if tool() != Tool::Select {
                bench.harness.key_press(Key::Escape);
                bench.draw();
            }
        }
        assert!(tool() == Tool::Select, "{id}");
    }

    bench.run("view.tool", &pick("cut"));
    bench.harness.get_by_label("Z").click();
    bench.draw();
    assert!(cut().is_some());
    bench.harness.key_press(Key::Escape);
    bench.draw();
    assert!(cut().is_none());
    assert!(tool() == Tool::Cut);
    bench.harness.key_press(Key::Escape);
    bench.draw();
    assert!(tool() == Tool::Select);
}

/// The Move tool on a box, and where the field "Move X" is.
fn moving_a_box() -> (PanelBench, View3dUiMod, ObjectId, Pos2) {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import_boxes(&[[[0.0; 3], [20.0; 3]]]);
    bench.wait_for_steps();
    pick_tool(&mut bench, "move");
    let field = bench
        .harness
        .get_by_role_and_label(Role::SpinButton, "Move X");
    let at = field.rect().center();
    (bench, ui_mod, model, at)
}

fn centre(bench: &PanelBench, model: ObjectId) -> DVec3 {
    bench.engine().world_box(model).unwrap().centre()
}

fn escape(bench: &mut PanelBench) {
    bench.harness.key_press(Key::Escape);
    bench.draw();
}

#[test]
fn escape_in_a_number_box_drops_what_was_typed() {
    let (mut bench, ui_mod, model, _) = moving_a_box();
    let before = centre(&bench, model);
    bench
        .harness
        .get_by_role_and_label(Role::SpinButton, "Move X")
        .click();
    bench.draw();
    bench.harness.event(Event::Text("30".to_owned()));
    bench.draw();

    escape(&mut bench);
    bench.draw();
    bench.wait_for_steps();
    assert_eq!(centre(&bench, model), before);
    assert!(lock(&ui_mod.shared).tool == Tool::Move);

    escape(&mut bench);
    assert!(lock(&ui_mod.shared).tool == Tool::Select);
}

#[test]
fn escape_takes_a_dragged_number_back() {
    let (mut bench, ui_mod, model, at) = moving_a_box();
    let before = centre(&bench, model);
    bench.harness.drag_at(at);
    bench.harness.step();
    bench.harness.hover_at(at + vec2(40.0, 0.0));
    bench.harness.step();
    bench.harness.step();
    bench.wait_for_steps();
    assert!(centre(&bench, model).x > before.x + 1.0);

    escape(&mut bench);
    bench.harness.drop_at(at + vec2(40.0, 0.0));
    bench.draw();
    bench.wait_for_steps();
    assert!(centre(&bench, model).abs_diff_eq(before, 1e-9));
    assert!(lock(&ui_mod.shared).tool == Tool::Move);

    escape(&mut bench);
    assert!(lock(&ui_mod.shared).tool == Tool::Select);
}

#[test]
fn escape_closes_a_menu_of_the_bar_and_nothing_else() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    bench.wait_for_steps();
    pick_tool(&mut bench, "cut");
    bench.harness.get_by_label("Z").click();
    bench.draw();
    for menu in ["Look", "Colours", "Show"] {
        bench.harness.get_by_label(menu).click();
        bench.draw();
        assert!(
            eframe::egui::Popup::is_any_open(&bench.harness.ctx),
            "{menu}"
        );

        escape(&mut bench);
        bench.draw();
        assert!(
            !eframe::egui::Popup::is_any_open(&bench.harness.ctx),
            "{menu}"
        );
        assert!(lock(&ui_mod.shared).tool == Tool::Cut, "{menu}");
        let plane = lock(&ui_mod.shared).drawn.expect("a view is drawn").2;
        assert!(plane.is_some(), "{menu}");
    }
}
