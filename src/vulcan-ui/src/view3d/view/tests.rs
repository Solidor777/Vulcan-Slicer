// SPDX-License-Identifier: AGPL-3.0-only
use eframe::egui::Key;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::Value;

use super::super::tests::view_with_commands;
use super::super::{Tool, lock};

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
