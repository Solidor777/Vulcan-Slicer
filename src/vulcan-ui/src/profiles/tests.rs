// SPDX-License-Identifier: AGPL-3.0-only

use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_graph::{Value, built_in_name};
use vulcan_profile::Kind;

use super::{OpenProfiles, ProfilesWindow, plate_bar};
use crate::fixtures::PanelBench;
use crate::properties::slice_step;
use crate::{PanelContext, PanelView};

impl PanelView for ProfilesWindow {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        self.show(ui.ctx(), cx, true);
    }
}

/// A bench with the saved resin "Grey", exposure 2.4 s, shown in the Profiles window.
fn bench() -> PanelBench {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    let mut bench = PanelBench::new(Box::new(window));
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("Grey".to_owned());
    bench.run("profile.new", &[("kind", resin()), ("name", name())]);
    let values = Value::Text(r#"{"exposure": 2.4}"#.to_owned());
    bench.run(
        "profile.set",
        &[("kind", resin()), ("name", name()), ("values", values)],
    );
    // The window was drawn before the resin was there.
    let window = bench.harness.get_by_label("Grey");
    window.click();
    bench.harness.run();
    bench
}

fn exposure_field(bench: &PanelBench) -> egui_kittest::Node<'_> {
    let harness = &bench.harness;
    harness.get_by_role_and_label(Role::SpinButton, "Exposure")
}

fn exposure(bench: &PanelBench) -> f64 {
    let node = exposure_field(bench);
    node.accesskit_node()
        .numeric_value()
        .expect("a number field")
}

fn type_exposure(bench: &mut PanelBench, text: &str) {
    exposure_field(bench).click();
    bench.harness.run();
    bench
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    bench.harness.event(egui::Event::Text(text.to_owned()));
    bench.harness.key_press(egui::Key::Enter);
    bench.harness.run();
}

#[test]
fn a_changed_value_shows_its_old_one_and_the_arrow_brings_it_back() {
    let mut bench = bench();
    assert!(bench.harness.query_by_label("was 2.40 s").is_none());

    type_exposure(&mut bench, "2.6");
    assert!(bench.harness.query_by_label("was 2.40 s").is_some());
    assert!((exposure(&bench) - 2.6).abs() < 1e-9);

    let reset = "Reset Exposure to the saved value";
    bench.harness.get_by_label(reset).click();
    bench.harness.run();
    assert!((exposure(&bench) - 2.4).abs() < 1e-9);
    assert!(bench.harness.query_by_label("was 2.40 s").is_none());
}

/// The bar above the 3D view as a panel.
struct Bar;

impl PanelView for Bar {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        plate_bar(ui, cx);
    }
}

#[test]
fn choosing_the_named_resin_again_takes_its_saved_values() {
    let mut bench = PanelBench::new(Box::new(Bar));
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("Grey".to_owned());
    let set_exposure = |bench: &mut PanelBench, values: &str| {
        let values = Value::Text(values.to_owned());
        let settings = [("kind", resin()), ("name", name()), ("values", values)];
        bench.run("profile.set", &settings);
    };
    let used = |bench: &PanelBench| {
        let document = bench.engine().session().editor().document();
        let (_, step) = slice_step(document).unwrap();
        let step = document.object(step).unwrap();
        step.value(&built_in_name("exposure")).cloned()
    };
    let choose = |bench: &mut PanelBench| {
        let drop_down = bench.harness.get_by_role_and_label(Role::ComboBox, "Resin");
        drop_down.click();
        bench.harness.run();
        let entries = bench.harness.get_all_by_label("Grey");
        entries.last().unwrap().click();
        bench.harness.run();
    };
    bench.run("profile.new", &[("kind", resin()), ("name", name())]);
    set_exposure(&mut bench, r#"{"exposure": 2.4}"#);
    choose(&mut bench);
    let first = used(&bench);
    set_exposure(&mut bench, r#"{"exposure": 3.0}"#);
    // The project is as one that was away while the resin was tuned: it holds the old values.
    bench.run("edit.undo", &[]);
    assert_eq!(used(&bench), first);

    choose(&mut bench);
    let taken = used(&bench);
    assert!(taken != first, "{taken:?}");
    let entries = bench.engine().session().editor().history().undo_len();
    // The same values again are no change.
    choose(&mut bench);
    let history = bench.engine().session().editor().history();
    assert_eq!(history.undo_len(), entries);
    bench.run("edit.undo", &[]);
    assert_eq!(used(&bench), first);
}

#[test]
fn closing_with_changes_offers_three_named_ways() {
    let mut bench = bench();
    type_exposure(&mut bench, "2.6");

    bench.harness.get_by_label("Close window").click();
    bench.harness.run();

    for button in ["Save to Grey", "Throw changes away", "Keep editing"] {
        assert!(bench.harness.query_by_label(button).is_some(), "{button}");
    }
}

#[test]
fn a_machine_is_found_by_part_of_its_name() {
    let mut bench = PanelBench::new(Box::new(Bar));
    bench
        .harness
        .get_by_role_and_label(Role::ComboBox, "Machine")
        .click();
    bench.harness.run();
    bench.harness.event(egui::Event::Text("satu 3".to_owned()));
    bench.harness.run();
    bench.harness.get_by_label("Elegoo");
    bench.harness.get_by_label("Elegoo Saturn 3");
    bench.harness.get_by_label("Elegoo Saturn 3 Ultra");
    for gone in ["Elegoo Saturn 4", "Anycubic", "Photon P1 Max"] {
        assert!(bench.harness.query_by_label(gone).is_none(), "{gone}");
    }

    bench
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    bench
        .harness
        .event(egui::Event::Text("mars 5 ultra".to_owned()));
    bench.harness.run();
    bench.harness.get_by_label("Not here? Make it with New.");
    assert!(bench.harness.query_by_label("Elegoo").is_none());
}

#[test]
fn the_bar_counts_what_a_file_leaves_out() {
    let mut bench = PanelBench::new(Box::new(Bar));
    let document = bench.engine().session().editor().document();
    let plate = slice_step(document).unwrap().0;
    let on_plate = |name: &str| {
        let name = Value::Text(name.to_owned());
        [("plate", Value::Ref(Some(plate))), ("name", name)]
    };
    bench.run("plate.set_machine", &on_plate("Anycubic Photon Mono X 6Ks"));
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("Grey".to_owned());
    bench.run("profile.new", &[("kind", resin()), ("name", name())]);
    let values = r#"{"bottom_rest_before_lift": 1.0, "normal_rest_after_lift": 2.0}"#;
    let values = Value::Text(values.to_owned());
    bench.run(
        "profile.set",
        &[("kind", resin()), ("name", name()), ("values", values)],
    );
    bench.run("plate.set_resin", &on_plate("Grey"));
    bench.harness.run();

    let count = "2 resin settings are not in .px6s files";
    bench.harness.get_by_label(count).hover();
    bench.harness.run();
    let hint = "Bottom rest before lift, Normal rest after lift";
    bench.harness.get_by_label(hint);
}

#[test]
fn gap_is_grey_without_tines() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::SupportType, "Mine".to_owned()));
    let mut bench = PanelBench::new(Box::new(window));
    let kind = || Value::Choice("support_type".to_owned());
    let name = || Value::Text("Mine".to_owned());
    bench.run("profile.new", &[("kind", kind()), ("name", name())]);
    let set_tines = |bench: &mut PanelBench, tines: bool| {
        let values = Value::Text(format!(r#"{{"tines": {tines}}}"#));
        bench.run(
            "profile.set",
            &[("kind", kind()), ("name", name()), ("values", values)],
        );
        bench.harness.run();
    };
    set_tines(&mut bench, false);
    // The window was drawn before the support type was there.
    bench.harness.get_by_label("Mine").click();
    bench.harness.run();
    let grey = |bench: &PanelBench| {
        let harness = &bench.harness;
        let gap = harness.get_by_role_and_label(Role::SpinButton, "Gap");
        gap.accesskit_node().is_disabled()
    };
    assert!(grey(&bench));

    set_tines(&mut bench, true);
    assert!(!grey(&bench));
}

#[test]
fn a_machine_that_is_partly_filled_in_is_saved_as_typed() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Machine, "Mine".to_owned()));
    let mut bench = PanelBench::new(Box::new(window));
    let kind = || Value::Choice("machine".to_owned());
    let name = || Value::Text("Mine".to_owned());
    bench.run("profile.new", &[("kind", kind()), ("name", name())]);
    let values = Value::Text(r#"{"file_type": "goo"}"#.to_owned());
    bench.run(
        "profile.set",
        &[("kind", kind()), ("name", name()), ("values", values)],
    );
    // The window was drawn before the machine was there.
    bench.harness.get_by_label("Mine").click();
    bench.harness.run();

    let type_of_file = bench.harness.get_by_role_and_label(Role::ComboBox, "Type");
    type_of_file.click();
    bench.harness.run();
    bench.harness.get_by_label("Not chosen").click();
    bench.harness.run();
    let width = bench
        .harness
        .get_by_role_and_label(Role::SpinButton, "Build size X");
    width.click();
    bench.harness.run();
    bench
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    bench.harness.event(egui::Event::Text("218".to_owned()));
    bench.harness.key_press(egui::Key::Enter);
    bench.harness.run();
    bench.harness.get_by_label("Save").click();
    bench.harness.run();

    let library = bench.engine().library();
    let saved = library.get(Kind::Machine, "Mine").unwrap();
    let value = |setting: &str| saved.values.get(&built_in_name(setting)).cloned();
    assert_eq!(value("size"), Some(Value::Point3([218.0, 0.0, 0.0].into())));
    assert_eq!(value("file_type"), Some(Value::Choice(String::new())));
}
