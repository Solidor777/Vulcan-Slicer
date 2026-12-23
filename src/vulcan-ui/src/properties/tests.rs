// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the settings panel, driven through one panel over a real engine.

use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_graph::scene::steps_of;
use vulcan_graph::{ObjectId, ParamName, Value};

use super::PropertiesView;
use crate::fixtures::PanelBench;

/// A panel showing the settings of the Place step of an imported model.
fn place_step() -> (PanelBench, ObjectId, ObjectId) {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    let model = bench.import();
    let step = steps_of(bench.engine().session().editor().document(), model)[1];
    let ids = Value::RefList(vec![model]);
    bench.run(
        "select.set",
        &[("objects", ids), ("step", Value::Ref(Some(step)))],
    );
    (bench, model, step)
}

fn value(bench: &PanelBench, object: ObjectId, name: &str) -> Value {
    let document = bench.engine().session().editor().document();
    let name = ParamName::new(name).unwrap();
    document
        .object(object)
        .unwrap()
        .value(&name)
        .unwrap()
        .clone()
}

fn entries(bench: &PanelBench) -> usize {
    bench
        .engine()
        .session()
        .editor()
        .history()
        .entries()
        .count()
}

fn point(bench: &PanelBench, step: ObjectId) -> glam::DVec3 {
    let Value::Point3(point) = value(bench, step, "move") else {
        panic!("move is a point");
    };
    point
}

#[test]
fn nothing_selected_says_so() {
    let bench = PanelBench::new(Box::new(PropertiesView));
    assert!(bench.harness.query_by_label("Nothing selected").is_some());
}

#[test]
fn a_changed_value_shows_its_default_and_an_arrow_that_reverts_it() {
    let (mut bench, _, step) = place_step();
    let before = point(&bench, step);
    assert!(bench.harness.query_by_label("Keep proportions").is_some());
    assert!(bench.harness.query_by_label("Kept key").is_none());
    let turn = "Reset Turn to default";
    assert!(bench.harness.query_by_label(turn).is_none());

    let count = entries(&bench);
    bench.harness.get_by_label("Turn X").click();
    bench.harness.run();
    bench.harness.get_by_label("Turn X").type_text("90");
    bench.harness.key_press(egui::Key::Enter);
    bench.harness.run();
    let Value::Rotation(angles) = value(&bench, step, "turn") else {
        panic!("turn is a rotation");
    };
    assert!((angles.x - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    assert_eq!((angles.y, angles.z), (0.0, 0.0));
    assert_eq!(entries(&bench), count + 1);
    assert_eq!(point(&bench, step), before);
    assert!(bench.harness.query_by_label("0.00 0.00 0.00 °").is_some());

    bench.harness.get_by_label(turn).click();
    bench.harness.run();
    assert_eq!(
        value(&bench, step, "turn"),
        Value::Rotation(glam::DVec3::ZERO)
    );
    assert!(bench.harness.query_by_label(turn).is_none());
}

#[test]
fn a_number_drag_is_one_history_entry() {
    let (mut bench, _, step) = place_step();
    let before = point(&bench, step);
    let count = entries(&bench);
    let start = bench.harness.get_by_label("Move X").rect().center();
    bench.harness.drag_at(start);
    bench.harness.run();
    for step_right in [20.0, 40.0, 60.0] {
        bench.harness.hover_at(start + egui::vec2(step_right, 0.0));
        bench.harness.run();
    }
    bench.harness.drop_at(start + egui::vec2(60.0, 0.0));
    bench.harness.run();
    let after = point(&bench, step);
    assert_ne!(after.x, before.x);
    assert_eq!((after.y, after.z), (before.y, before.z));
    assert_eq!(entries(&bench), count + 1);
}

#[test]
fn a_models_checkbox_writes_through_its_command() {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    let model = bench.import();
    let visible = bench.harness.get_by_label("Visible");
    assert!(!visible.accesskit_node().is_disabled());
    visible.click();
    bench.harness.run();
    assert_eq!(value(&bench, model, "visible"), Value::Bool(false));
    assert!(
        bench
            .harness
            .query_by_label("Reset Visible to default")
            .is_some()
    );
}
