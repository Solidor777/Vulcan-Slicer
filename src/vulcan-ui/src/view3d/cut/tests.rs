// SPDX-License-Identifier: AGPL-3.0-only
use egui_kittest::kittest::Queryable;
use glam::DVec3;
use vulcan_cmd::Value;
use vulcan_graph::{KindId, ObjectId, scene};

use super::super::tests::{click_until, graphics, on_screen, settle, view_with_commands};
use super::super::{Tool, lock};
use crate::fixtures::PanelBench;

/// The models of the project.
fn models(bench: &PanelBench) -> Vec<ObjectId> {
    let kind = KindId::parse(scene::MODEL).unwrap();
    let document = bench.engine().session().editor().document();
    let models = document.objects_of_kind(&kind);
    models.map(|model| model.id()).collect()
}

/// Presses the button named `label` and waits for what it did.
fn press(bench: &mut PanelBench, label: &str) {
    bench.harness.get_by_label(label).click();
    bench.draw();
    bench.wait_for_steps();
}

#[test]
fn cut_shows_the_whole_model_until_a_plane_is_set() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    let model = bench.import();
    bench.run("view.tool", &[("tool", Value::Choice("cut".to_owned()))]);
    settle(&mut bench);
    let cut = || lock(&ui_mod.shared).drawn.expect("a view is drawn").2;
    assert!(cut().is_none());

    let frame = bench.engine().evaluator().frames().end(model);
    let on_front = on_screen(&ui_mod, frame.transform_point3(DVec3::new(3.0, 0.0, 3.0)));
    click_until(&mut bench, on_front, "the face sets the plane", |_| {
        cut().is_some()
    });
}

#[test]
fn cut_now_leaves_the_tool() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    bench.wait_for_steps();
    bench.run("view.tool", &[("tool", Value::Choice("cut".to_owned()))]);
    press(&mut bench, "Z");
    press(&mut bench, "Cut now");

    assert_eq!(lock(&ui_mod.shared).tool, Tool::Select);
    assert_eq!(models(&bench).len(), 2);
}

#[test]
fn choosing_both_again_brings_the_half_back() {
    let (mut bench, _ui_mod) = view_with_commands();
    let model = bench.import();
    bench.wait_for_steps();
    bench.run("view.tool", &[("tool", Value::Choice("cut".to_owned()))]);
    press(&mut bench, "Z");
    press(&mut bench, "Cut now");
    assert_eq!(models(&bench).len(), 2);
    bench.run("view.tool", &[("tool", Value::Choice("cut".to_owned()))]);

    let half = models(&bench).into_iter().find(|&id| id != model).unwrap();
    bench.run("object.delete", &[("objects", Value::RefList(vec![half]))]);
    bench.wait_for_steps();
    assert_eq!(models(&bench).len(), 1);

    press(&mut bench, "Keep both");
    assert_eq!(models(&bench).len(), 2);
}
