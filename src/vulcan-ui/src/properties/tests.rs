// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the settings panel, driven through one panel over a real engine.

use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::plate::changes;
use vulcan_cmd::slice::SliceState;
use vulcan_graph::scene::steps_of;
use vulcan_graph::{ObjectId, ParamName, Unit, Value};

use super::{PropertiesView, fill_in, slice_step};
use crate::fixtures::PanelBench;
use crate::{PanelContext, PanelView};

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
    let turn = "Reset Rotate to default";
    assert!(bench.harness.query_by_label(turn).is_none());

    let count = entries(&bench);
    bench.harness.get_by_label("Rotate X").click();
    bench.harness.run();
    bench.harness.get_by_label("Rotate X").type_text("90");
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
fn a_place_after_supports_offers_no_tilt_scale_or_height() {
    let (mut bench, model, _) = place_step();
    let supports = ("kind", Value::Text("step.supports".to_owned()));
    bench.run("step.add", &[("model", Value::Ref(Some(model))), supports]);
    let last = *steps_of(bench.engine().session().editor().document(), model)
        .last()
        .unwrap();
    let kind = ("kind", Value::Text("step.place".to_owned()));
    let after = ("after", Value::Ref(Some(last)));
    bench.run(
        "step.add",
        &[("model", Value::Ref(Some(model))), kind, after],
    );

    let disabled = |label: &str| {
        let field = bench.harness.get_by_label(label);
        field.accesskit_node().is_disabled()
    };
    for label in ["Rotate X", "Rotate Y", "Move Z"] {
        assert!(disabled(label), "{label}");
    }
    for label in ["Rotate Z", "Move X", "Move Y"] {
        assert!(!disabled(label), "{label}");
    }
    for label in ["Scale X", "Scale Y", "Scale Z", "Keep proportions"] {
        assert!(bench.harness.query_by_label(label).is_none(), "{label}");
    }
    let note = "Set tilt, scale and height in Tilt and size, before the supports.";
    assert!(bench.harness.query_by_label(note).is_some());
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

#[test]
fn a_models_settings_show_its_size() {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    bench.import_boxes(&[[[0.0; 3], [10.0, 20.0, 30.0]]]);
    bench.wait_for_steps();
    bench.draw();

    let size = "Size 10.00 × 20.00 × 30.00 mm";
    assert!(bench.harness.query_by_label(size).is_some());
}

#[test]
fn a_changed_exposure_shows_the_profile_value_under_it() {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    // Tall enough that every setting of the step shows with no scroll bar over the arrows.
    bench.harness.set_size(egui::vec2(700.0, 1600.0));
    let kind = || ("kind", Value::Choice("resin".to_owned()));
    let resin = || ("name", Value::Text("My grey".to_owned()));
    bench.run("profile.new", &[kind(), resin()]);
    let values = Value::Text(r#"{"exposure": 7.25}"#.to_owned());
    bench.run("profile.set", &[kind(), resin(), ("values", values)]);
    let (plate, step) = slice_step(bench.engine().session().editor().document()).unwrap();
    bench.run(
        "plate.set_resin",
        &[("plate", Value::Ref(Some(plate))), resin()],
    );
    let ids = Value::RefList(vec![plate]);
    bench.run(
        "select.set",
        &[("objects", ids), ("step", Value::Ref(Some(step)))],
    );
    let reset = "Reset Exposure to the resin's value";
    assert!(bench.harness.query_by_label(reset).is_none());

    let seconds = |value| Value::Number {
        value,
        unit: Unit::Second,
    };
    let target = ("step", Value::Ref(Some(step)));
    let name = ("name", Value::Text("exposure".to_owned()));
    bench.run("step.set", &[target, name, ("value", seconds(9.5))]);
    assert!(bench.harness.query_by_label_contains("7.25").is_some());

    bench.harness.get_by_label(reset).click();
    bench.harness.run();
    assert_eq!(value(&bench, step, "exposure"), seconds(7.25));
    assert!(bench.harness.query_by_label(reset).is_none());
}

/// The settings panel under a button that asks for a value as a "Fill in" button does.
struct Asking(PropertiesView);

impl PanelView for Asking {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        if ui.button("Ask").clicked() {
            let setting = ParamName::new("normal_lift_1").unwrap();
            fill_in(ui.ctx(), cx, setting);
        }
        self.0.ui(ui, cx);
    }
}

/// Selects the Slice step, so that the settings panel shows it.
fn show_slice_step(bench: &mut PanelBench) -> (ObjectId, ObjectId) {
    let (plate, step) = slice_step(bench.engine().session().editor().document()).unwrap();
    let ids = Value::RefList(vec![plate]);
    bench.run(
        "select.set",
        &[("objects", ids), ("step", Value::Ref(Some(step)))],
    );
    (plate, step)
}

#[test]
fn fill_in_puts_the_cursor_into_the_missing_box() {
    let mut bench = PanelBench::new(Box::new(Asking(PropertiesView)));
    bench.harness.set_size(egui::vec2(700.0, 1600.0));
    bench.pick_resin();
    show_slice_step(&mut bench);
    bench
        .harness
        .get_by_role_and_label(Role::DisclosureTriangle, "Movement")
        .click();
    bench.harness.run();
    assert!(
        bench
            .harness
            .query_by_label("Lift distance stage 1")
            .is_none()
    );
    // Too low to show the group without scrolling.
    bench.harness.set_size(egui::vec2(700.0, 250.0));
    bench.harness.run();

    bench.harness.get_by_label("Ask").click();
    bench.harness.run();
    let field = bench
        .harness
        .get_by_role_and_label(Role::SpinButton, "Lift distance stage 1");
    assert!(field.accesskit_node().is_focused());
    let panel = bench.harness.ctx.content_rect();
    assert!(panel.contains_rect(field.rect()), "{:?}", field.rect());
}

#[test]
fn undo_takes_every_change_back_at_once() {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    bench.pick_resin();
    let (plate, step) = show_slice_step(&mut bench);
    let seconds = |value| Value::Number {
        value,
        unit: Unit::Second,
    };
    let was = value(&bench, step, "exposure");
    for name in ["exposure", "bottom_exposure"] {
        let target = ("step", Value::Ref(Some(step)));
        let name = ("name", Value::Text(name.to_owned()));
        bench.run("step.set", &[target, name, ("value", seconds(9.5))]);
    }
    // The layer height that the bench sets is the third.
    assert!(bench.harness.query_by_label("3 changes").is_some());

    let count = entries(&bench);
    bench.harness.get_by_label("Undo").click();
    bench.harness.run();
    assert_eq!(entries(&bench) - count, 1);
    let document = bench.engine().session().editor().document();
    assert_eq!(changes(document, plate), []);
    assert_eq!(value(&bench, step, "exposure"), was);
    assert!(bench.harness.query_by_label("3 changes").is_none());
}

#[test]
fn a_typed_price_is_kept_and_charged_as_typed() {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    bench.harness.set_size(egui::vec2(700.0, 1600.0));
    // 100 by 100 by 2 mm: 20 ml.
    bench.import_boxes(&[[[0.0; 3], [100.0, 100.0, 2.0]]]);
    bench.pick_resin();
    let (plate, step) = show_slice_step(&mut bench);
    let price = "Price per litre";
    if bench.harness.query_by_label(price).is_none() {
        let group = Role::DisclosureTriangle;
        bench.harness.get_by_role_and_label(group, "Resin").click();
        bench.harness.run();
    }

    let field = |bench: &mut PanelBench| {
        let harness = &bench.harness;
        harness
            .get_by_role_and_label(Role::SpinButton, price)
            .click();
    };
    field(&mut bench);
    bench.harness.run();
    bench
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    bench.harness.event(egui::Event::Text("40".to_owned()));
    bench.harness.key_press(egui::Key::Enter);
    bench.harness.run();

    let Value::Number { value: stored, .. } = value(&bench, step, "price") else {
        panic!("a price is a number");
    };
    assert_eq!(stored, 40.0);
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    let cost = bench.engine().slice(plate).numbers.and_then(|n| n.price);
    assert!((cost.unwrap() - 0.8).abs() < 1e-3, "{cost:?}");
    assert!(bench.harness.query_by_label_contains("40.00 %").is_none());
}

#[test]
fn several_models_take_an_exposure_together() {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    let models = [bench.import(), bench.import()];
    bench.pick_resin();
    let ids = Value::RefList(models.to_vec());
    bench.run("select.set", &[("objects", ids)]);
    let field = bench
        .harness
        .get_by_role_and_label(Role::SpinButton, "Exposure");
    assert!(!field.accesskit_node().is_disabled());
    field.click();
    bench.harness.run();
    bench.harness.event(egui::Event::Text("60".to_owned()));
    bench.harness.key_press(egui::Key::Enter);
    bench.harness.run();

    for model in models {
        let seconds = Value::Number {
            value: 60.0,
            unit: Unit::Second,
        };
        assert_eq!(value(&bench, model, "exposure"), seconds);
    }
}
