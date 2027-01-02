// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::{Arc, Mutex};

use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::JobState;
use vulcan_cmd::engine::{Engine, Ran};
use vulcan_cmd::plate::{missing, picked_resin};
use vulcan_graph::{ParamType, Value, built_in_name};
use vulcan_profile::{Kind, Library, Profile, maker};

use super::machines::printer_name;
use super::{OpenProfiles, ProfileText, ProfilesWindow, plate_bar};
use crate::fixtures::{PanelBench, pick_printer, scratch_dir};
use crate::properties::{PropertiesView, slice_step};
use crate::strings::TextKey;
use crate::{
    AppDirs, FileDialogs, FileKind, PanelContext, PanelView, PendingPick, PickReply, ShellApp,
    ShellConfig,
};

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

/// The bar above the settings of the selected object or step.
struct BarAndSettings(PropertiesView);

impl PanelView for BarAndSettings {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        plate_bar(ui, cx);
        self.0.ui(ui, cx);
    }
}

#[test]
fn a_support_time_shows_what_it_means_for_the_printer() {
    let mut bench = PanelBench::new(Box::new(BarAndSettings(PropertiesView)));
    // Tall enough that every setting of the step shows.
    bench.harness.set_size(egui::vec2(900.0, 1600.0));
    let document = bench.engine().session().editor().document();
    let (plate, step) = slice_step(document).unwrap();
    let on_plate = |name: &str| {
        let name = Value::Text(name.to_owned());
        [("plate", Value::Ref(Some(plate))), ("name", name)]
    };
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("Grey".to_owned());
    bench.run("profile.new", &[("kind", resin()), ("name", name())]);
    let values = Value::Text(r#"{"exposure": 2.0, "support_exposure": 3.0}"#.to_owned());
    bench.run(
        "profile.set",
        &[("kind", resin()), ("name", name()), ("values", values)],
    );
    bench.run("plate.set_resin", &on_plate("Grey"));
    bench.run(
        "select.set",
        &[
            ("objects", Value::RefList(vec![plate])),
            ("step", Value::Ref(Some(step))),
        ],
    );
    let shows = |bench: &PanelBench, text: &str| bench.harness.query_by_label(text).is_some();
    assert!(shows(&bench, "1 s more than Exposure"));
    assert!(!shows(&bench, "Same as the model"));
    let left_out = "1 setting changes in";
    assert!(bench.harness.query_by_label_contains(left_out).is_none());

    bench.run("plate.set_machine", &on_plate("Anycubic Photon Mono X 6Ks"));
    bench.harness.run();
    assert!(shows(&bench, "Same as the model"));
    assert!(bench.harness.query_by_label_contains(left_out).is_some());
}

#[test]
fn a_time_that_comes_out_the_same_is_said_where_it_is_set() {
    let mut bench = PanelBench::new(Box::new(BarAndSettings(PropertiesView)));
    bench.harness.set_size(egui::vec2(900.0, 1600.0));
    let model = bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 6.0]]]);
    let other = bench.import_boxes(&[[[20.0, 0.0, 0.0], [30.0, 10.0, 6.0]]]);
    let document = bench.engine().session().editor().document();
    let (plate, step) = slice_step(document).unwrap();
    let held = document.object(plate).unwrap();
    let Some(Value::Text(machine)) = held.value(&built_in_name("machine")) else {
        panic!("the plate has no machine");
    };
    let mut machine = Profile::from_text(machine).unwrap();
    for (setting, value) in [
        ("file_type", Value::Choice("anycubic".to_owned())),
        ("file_version", Value::Choice("1".to_owned())),
        ("file_ending", Value::Text("pws".to_owned())),
        ("times_in_layer", Value::Choice("grey".to_owned())),
    ] {
        machine.set(&built_in_name(setting), value).unwrap();
    }
    let set = |bench: &mut PanelBench, object, setting: &str, value| {
        let settings = [
            ("objects", Value::RefList(vec![object])),
            ("name", Value::Text(setting.to_owned())),
            ("value", value),
        ];
        bench.run("object.set", &settings);
    };
    set(&mut bench, plate, "machine", Value::Text(machine.to_text()));
    let name = Value::Text("Grey".to_owned());
    bench.run("profile.new_from_start", &[("name", name)]);
    let seconds = |value| Value::Number {
        value,
        unit: vulcan_graph::Unit::Second,
    };
    // The start resin lights 3 s and leaves the support time empty. The file has no grey for
    // 2.9 s of 3 s.
    let settings = [
        ("step", Value::Ref(Some(step))),
        ("name", Value::Text("support_exposure".to_owned())),
        ("value", seconds(2.9)),
    ];
    bench.run("step.set", &settings);
    let spot = Value::Spot {
        at: glam::DVec3::new(5.0, 5.0, 0.0),
        facing: -glam::DVec3::Z,
        origin: 0,
    };
    let place = [("model", Value::Ref(Some(model))), ("spot", spot)];
    let Ran::Job(job) = bench.run("support.place", &place) else {
        panic!("support.place is a job");
    };
    bench.wait_until("the support is placed", |engine| {
        let running = engine.jobs().iter();
        let mut running = running.filter(|of| of.state == JobState::Running);
        !running.any(|of| of.id == job) && engine.is_settled()
    });
    let select = |bench: &mut PanelBench, objects, step| {
        let settings = [
            ("objects", Value::RefList(objects)),
            ("step", Value::Ref(step)),
        ];
        bench.run("select.set", &settings);
        bench.harness.run();
    };
    let shows = |bench: &PanelBench, text: &str| bench.harness.query_by_label(text).is_some();

    select(&mut bench, vec![plate], Some(step));
    let same = "Comes out the same as the model on this printer.";
    assert!(shows(&bench, same));
    assert!(!shows(&bench, "0.1 s less than Exposure"));
    assert!(shows(&bench, "Resin: Same as the model"));

    set(&mut bench, other, "exposure", seconds(2.9));
    select(&mut bench, vec![other], None);
    let same = "Comes out the same as another part on this printer.";
    assert!(shows(&bench, same));
    assert!(!shows(&bench, "0.1 s less than the resin"));
    assert!(shows(&bench, "Resin: 3.00 s"));
    assert!(!shows(&bench, "Same as the resin"));
}

#[test]
fn the_profiles_window_says_when_a_support_time_comes_out_the_same() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    let mut bench = PanelBench::new(Box::new(window));
    bench.harness.set_size(egui::vec2(900.0, 1600.0));
    let document = bench.engine().session().editor().document();
    let (plate, _) = slice_step(document).unwrap();
    let held = document.object(plate).unwrap();
    let Some(Value::Text(machine)) = held.value(&built_in_name("machine")) else {
        panic!("the plate has no machine");
    };
    let mut machine = Profile::from_text(machine).unwrap();
    for (setting, value) in [
        ("file_type", Value::Choice("anycubic".to_owned())),
        ("file_version", Value::Choice("1".to_owned())),
        ("file_ending", Value::Text("pws".to_owned())),
        ("times_in_layer", Value::Choice("grey".to_owned())),
    ] {
        machine.set(&built_in_name(setting), value).unwrap();
    }
    let settings = [
        ("objects", Value::RefList(vec![plate])),
        ("name", Value::Text("machine".to_owned())),
        ("value", Value::Text(machine.to_text())),
    ];
    bench.run("object.set", &settings);
    let name = || Value::Text("Grey".to_owned());
    bench.run("profile.new_from_start", &[("name", name())]);
    // The start resin lights 3 s, and the file has no grey for 2.9 s of 3 s.
    let values = Value::Text(r#"{"support_exposure": 2.9}"#.to_owned());
    let resin = Value::Choice("resin".to_owned());
    bench.run(
        "profile.set",
        &[("kind", resin), ("name", name()), ("values", values)],
    );
    bench.harness.get_by_label("Grey").click();
    bench.harness.run();

    let shows = |text: &str| bench.harness.query_by_label(text).is_some();
    assert!(shows("Comes out the same as the model on this printer."));
    assert!(!shows("0.1 s less than Exposure"));
}

#[test]
fn light_power_is_shown_only_for_a_printer_whose_files_hold_it() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    let mut views = [
        PanelBench::new(Box::new(window)),
        PanelBench::new(Box::new(PropertiesView)),
    ];
    for bench in &mut views {
        bench.harness.set_size(egui::vec2(900.0, 1600.0));
        let document = bench.engine().session().editor().document();
        let (plate, step) = slice_step(document).unwrap();
        let on_plate = |name: &str| {
            let name = Value::Text(name.to_owned());
            [("plate", Value::Ref(Some(plate))), ("name", name)]
        };
        let resin = Value::Choice("resin".to_owned());
        let name = Value::Text("Grey".to_owned());
        bench.run("profile.new", &[("kind", resin), ("name", name)]);
        bench.run("plate.set_resin", &on_plate("Grey"));
        let ids = Value::RefList(vec![plate]);
        bench.run(
            "select.set",
            &[("objects", ids), ("step", Value::Ref(Some(step)))],
        );
        bench.harness.run();
        // The window was drawn before the resin was there.
        if let Some(window) = bench.harness.query_by_label("Grey") {
            window.click();
            bench.harness.run();
        }
        let shown =
            |bench: &PanelBench, label| bench.harness.query_all_by_label(label).next().is_some();
        assert!(shown(bench, "Bottom layers"));
        assert!(!shown(bench, "Light power"));
        assert!(!shown(bench, "Bottom light power"));

        bench.run("plate.set_machine", &on_plate("Elegoo Saturn 3"));
        bench.harness.run();
        assert!(shown(bench, "Light power"));
        assert!(shown(bench, "Bottom light power"));
    }
}

#[test]
fn closing_with_changes_offers_three_named_ways() {
    let mut bench = bench();
    type_exposure(&mut bench, "2.6");

    bench.harness.get_by_label("Close window").click();
    bench.harness.run();

    for button in ["Save to Grey", "Discard", "Keep editing"] {
        assert!(bench.harness.query_by_label(button).is_some(), "{button}");
    }
}

#[test]
fn a_machine_is_found_by_part_of_its_name() {
    let mut bench = PanelBench::new(Box::new(Bar));
    bench
        .harness
        .get_by_role_and_label(Role::ComboBox, "Printer")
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
    // The files of this printer hold one pause, which the rests round the lift are added to.
    bench.run("plate.set_machine", &on_plate("Elegoo Saturn"));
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

    let count = "2 settings change in .ctb files";
    bench.harness.get_by_label(count).hover();
    bench.harness.run();
    bench
        .harness
        .get_by_label("Bottom pre-lift rest, Normal post-lift rest");
}

#[test]
fn an_old_return_speed_that_still_sets_the_print_is_shown() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    let mut views = [
        PanelBench::new(Box::new(window)),
        PanelBench::new(Box::new(PropertiesView)),
    ];
    for bench in &mut views {
        bench.harness.set_size(egui::vec2(900.0, 1600.0));
        let document = bench.engine().session().editor().document();
        let (plate, step) = slice_step(document).unwrap();
        let on_plate = |name: &str| {
            let name = Value::Text(name.to_owned());
            [("plate", Value::Ref(Some(plate))), ("name", name)]
        };
        let resin = || Value::Choice("resin".to_owned());
        let name = || Value::Text("Grey".to_owned());
        bench.run("plate.set_machine", &on_plate("Elegoo Saturn"));
        bench.run("profile.new", &[("kind", resin()), ("name", name())]);
        let speeds = |bench: &mut PanelBench, bottom: f64, normal: f64| {
            let values = format!(
                r#"{{"bottom_return_1_speed": {bottom}, "normal_return_1_speed": {normal}}}"#
            );
            let values = [
                ("kind", resin()),
                ("name", name()),
                ("values", Value::Text(values)),
            ];
            bench.run("profile.set", &values);
            bench.run("plate.set_resin", &on_plate("Grey"));
            bench.harness.run();
        };
        speeds(bench, 1.667, 2.5);
        let ids = Value::RefList(vec![plate]);
        bench.run(
            "select.set",
            &[("objects", ids), ("step", Value::Ref(Some(step)))],
        );
        bench.harness.run();
        // The window was drawn before the resin was there.
        if let Some(window) = bench.harness.query_by_label("Grey") {
            window.click();
            bench.harness.run();
        }
        let hidden = "Bottom return speed stage 1";
        let shown = |bench: &PanelBench| bench.harness.query_all_by_label(hidden).next().is_some();
        assert!(shown(bench));
        assert!(bench.harness.query_by_label("not in file").is_some());
        assert!(bench.harness.query_by_label("changed in file").is_some());

        speeds(bench, 1.667, 3.0);
        assert!(shown(bench));

        speeds(bench, 3.0, 3.0);
        assert!(!shown(bench));
    }
}

/// Drags the bottom return speed of a .ctb resin up past the normal one, where its row goes, and
/// asserts that the rest below it keeps its value.
fn drag_past_where_the_row_goes(view: Box<dyn PanelView>) {
    let mut bench = PanelBench::new(view);
    bench.harness.set_size(egui::vec2(900.0, 1600.0));
    let document = bench.engine().session().editor().document();
    let (plate, step) = slice_step(document).unwrap();
    let on_plate = |name: &str| {
        let name = Value::Text(name.to_owned());
        [("plate", Value::Ref(Some(plate))), ("name", name)]
    };
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("Grey".to_owned());
    bench.run("plate.set_machine", &on_plate("Elegoo Saturn"));
    bench.run("profile.new", &[("kind", resin()), ("name", name())]);
    let values = r#"{"bottom_return_1_speed": 1.667, "normal_return_1_speed": 2.5,
        "bottom_rest_before_exposure": 1.0}"#;
    let values = Value::Text(values.to_owned());
    bench.run(
        "profile.set",
        &[("kind", resin()), ("name", name()), ("values", values)],
    );
    bench.run("plate.set_resin", &on_plate("Grey"));
    // The Slice settings have their line of changes before the drag begins, which would otherwise
    // come above the rows with the first change.
    let layers = [
        ("step", Value::Ref(Some(step))),
        ("name", Value::Text("bottom_layers".to_owned())),
        ("value", Value::Int(3)),
    ];
    bench.run("step.set", &layers);
    let ids = Value::RefList(vec![plate]);
    bench.run(
        "select.set",
        &[("objects", ids), ("step", Value::Ref(Some(step)))],
    );
    bench.harness.run();
    // The window was drawn before the resin was there.
    if let Some(window) = bench.harness.query_by_label("Grey") {
        window.click();
        bench.harness.run();
    }
    let speed = "Bottom return speed stage 1";
    let rest = |bench: &PanelBench| {
        let node = bench
            .harness
            .get_by_role_and_label(Role::SpinButton, "Bottom pre-exposure rest");
        node.accesskit_node().numeric_value()
    };
    assert_eq!(rest(&bench), Some(1.0));

    let speed_box = bench.harness.get_by_role_and_label(Role::SpinButton, speed);
    let mut at = speed_box.rect().center();
    bench.harness.drag_at(at);
    bench.harness.step();
    // The drag goes on well after the row has gone.
    let mut after = 0;
    for _ in 0..200 {
        at.x += 10.0;
        bench.harness.hover_at(at);
        bench.harness.step();
        let gone = bench.harness.query_all_by_label(speed).next().is_none();
        after += u32::from(gone);
        if after == 20 {
            break;
        }
    }
    bench.harness.drop_at(at);
    bench.harness.run();

    assert_eq!(after, 20, "the drag did not reach where the row goes");
    assert_eq!(rest(&bench), Some(1.0));
}

#[test]
fn a_drag_in_the_slice_settings_keeps_to_the_setting_it_began_on() {
    drag_past_where_the_row_goes(Box::new(PropertiesView));
}

#[test]
fn a_drag_in_the_profiles_window_keeps_to_the_setting_it_began_on() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    drag_past_where_the_row_goes(Box::new(window));
}

#[test]
fn a_resin_shows_the_settings_of_its_own_printer() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    let mut bench = PanelBench::new(Box::new(window));
    bench.harness.set_size(egui::vec2(900.0, 1600.0));
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("Grey".to_owned());
    bench.run("profile.new", &[("kind", resin()), ("name", name())]);
    // The plate's printer is another one, whose files hold light power and bottom layers.
    let values = Value::Text(r#"{"machine": "Prusa SL1"}"#.to_owned());
    bench.run(
        "profile.set",
        &[("kind", resin()), ("name", name()), ("values", values)],
    );
    bench.harness.get_by_label("Grey").click();
    bench.harness.run();

    let shown = |label| bench.harness.query_all_by_label(label).next().is_some();
    assert!(shown("Exposure"));
    for hidden in ["Bottom layers", "Light power", "Bottom light power"] {
        assert!(!shown(hidden), "{hidden}");
    }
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
    // The window was drawn before the machine was there, at the printer in use further down.
    bench.harness.get_by_label("Mine").scroll_to_me();
    bench.harness.run();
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

/// The name of the resin on the bench's plate.
fn resin_in_use(bench: &PanelBench) -> Option<String> {
    let document = bench.engine().session().editor().document();
    let (plate, _) = slice_step(document).unwrap();
    picked_resin(document, plate).map(|resin| resin.name)
}

/// Makes the resin "Grey" of start values and gives it to the plate.
fn start_grey(bench: &mut PanelBench) {
    let name = Value::Text("Grey".to_owned());
    bench.run("profile.new_from_start", &[("name", name)]);
}

#[test]
fn a_new_resin_starts_complete() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::NewResin);
    let mut bench = PanelBench::new(Box::new(window));

    bench.harness.event(egui::Event::Text("Grey".to_owned()));
    bench.harness.run();
    bench.harness.key_press(egui::Key::Enter);
    bench.harness.run();

    assert_eq!(resin_in_use(&bench).as_deref(), Some("Grey"));
    let library = bench.engine().library();
    let resin = library.get(Kind::Resin, "Grey").unwrap();
    assert!(missing(None, resin).is_empty());
}

/// Writes a print file of a block, sliced with start values.
fn print_file(path: &std::path::Path) {
    let mut bench = PanelBench::new(Box::new(Bar));
    bench.import_boxes(&[[[0.0, 0.0, 0.0], [5.0, 5.0, 2.0]]]);
    start_grey(&mut bench);
    let ended = |bench: &mut PanelBench, ran: Ran| {
        let Ran::Job(job) = ran else {
            panic!("slicing and saving are jobs");
        };
        bench.wait_until("the job ends", |engine: &Engine| {
            !engine
                .jobs()
                .iter()
                .any(|running| running.id == job && running.state == JobState::Running)
        });
    };
    let ran = bench.run("slice.run", &[]);
    ended(&mut bench, ran);
    let ran = bench.run("slice.save", &[("path", Value::Path(path.to_owned()))]);
    ended(&mut bench, ran);
    assert!(path.exists());
}

/// A file picker that answers with one file.
struct Picks(std::path::PathBuf);

impl FileDialogs for Picks {
    fn pick_open(&self, _title: &str, _kinds: &[FileKind]) -> PendingPick {
        PendingPick::answered(Some(self.0.clone()))
    }

    fn pick_open_many(
        &self,
        _title: &str,
        _kinds: &[FileKind],
    ) -> PendingPick<Vec<std::path::PathBuf>> {
        PendingPick::answered(None)
    }

    fn pick_save(&self, _title: &str, _kinds: &[FileKind], _suggested_name: &str) -> PendingPick {
        PendingPick::answered(None)
    }
}

/// The whole program with a window of 1280 by 800 points, its file pickers answered by `dialogs`.
fn program(
    dirs: AppDirs,
    dialogs: Box<dyn FileDialogs>,
) -> egui_kittest::Harness<'static, ShellApp> {
    let config = ShellConfig::new(dirs).with_file_dialogs(dialogs);
    let app = ShellApp::new(config).unwrap();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut ShellApp| {
                app.logic(ui.ctx());
                app.frame(ui);
            },
            app,
        );
    frames(&mut harness);
    harness
}

fn frames(harness: &mut egui_kittest::Harness<'_, ShellApp>) {
    for _ in 0..4 {
        harness.step();
    }
}

/// Asks for a resin called `name` from a print file, from the bar's list of resins.
fn create_from_print(harness: &mut egui_kittest::Harness<'_, ShellApp>, name: &str) {
    harness
        .get_by_role_and_label(Role::ComboBox, "Resin")
        .click();
    frames(harness);
    harness.get_by_label("New resin").click();
    frames(harness);
    harness.event(egui::Event::Text(name.to_owned()));
    frames(harness);
    harness.get_by_label("A print file").click();
    frames(harness);
    harness.get_by_label("Create").click();
    frames(harness);
    frames(harness);
}

/// A file picker that answers when the test does.
#[derive(Default)]
struct Waits(Arc<Mutex<Option<PickReply>>>);

impl FileDialogs for Waits {
    fn pick_open(&self, _title: &str, _kinds: &[FileKind]) -> PendingPick {
        let (reply, pick) = PendingPick::channel();
        *self.0.lock().unwrap() = Some(reply);
        pick
    }

    fn pick_open_many(
        &self,
        _title: &str,
        _kinds: &[FileKind],
    ) -> PendingPick<Vec<std::path::PathBuf>> {
        PendingPick::answered(None)
    }

    fn pick_save(&self, _title: &str, _kinds: &[FileKind], _suggested_name: &str) -> PendingPick {
        PendingPick::answered(None)
    }
}

#[test]
fn a_profile_file_picked_after_the_window_closed_reaches_the_plate() {
    let folder = scratch_dir();
    let file = folder.join("amber.json");
    std::fs::write(&file, Profile::new(Kind::Resin, "Amber").to_text()).unwrap();
    let data = folder.join("data");
    pick_printer(&data);
    let dirs = AppDirs {
        config: folder.join("config"),
        data,
    };
    let dialogs = Waits::default();
    let reply = Arc::clone(&dialogs.0);
    let mut harness = program(dirs, Box::new(dialogs));
    create_from_print(&mut harness, "Read");
    harness.get_by_label("Close window").click();
    frames(&mut harness);

    let reply = reply.lock().unwrap().take().expect("a picker is open");
    reply.send(Some(file));
    frames(&mut harness);

    let bar = harness.get_by_role_and_label(Role::ComboBox, "Resin");
    assert_eq!(bar.accesskit_node().value().as_deref(), Some("Amber"));
}

// The picker belongs to the program, so this runs the whole of it.
#[test]
fn a_resin_can_start_from_a_print_file() {
    let folder = scratch_dir();
    let print = folder.join("block.pp1m");
    print_file(&print);
    let data = folder.join("data");
    pick_printer(&data);
    let dirs = AppDirs {
        config: folder.join("config"),
        data: data.clone(),
    };
    let mut harness = program(dirs, Box::new(Picks(print)));
    create_from_print(&mut harness, "Read");

    let bar = harness.get_by_role_and_label(Role::ComboBox, "Resin");
    assert_eq!(bar.accesskit_node().value().as_deref(), Some("Read"));
    let library = Library::open(&data.join("profiles"));
    let resin = library.get(Kind::Resin, "Read").unwrap();
    let from = resin.values.get(&built_in_name("values_from"));
    assert_eq!(from, Some(&Value::Text("read from block.pp1m".to_owned())));
}

#[test]
fn the_window_opens_on_the_printer_in_use() {
    let mut window = ProfilesWindow::default();
    window.reveal();
    // The bench's projects use the P1 Max, which the list does not put first.
    let bench = PanelBench::new(Box::new(window));

    bench
        .harness
        .get_by_role_and_label(Role::Label, "Anycubic Photon P1 Max");
}

#[test]
fn an_incomplete_resin_names_all_it_lacks() {
    let mut bench = PanelBench::new(Box::new(Bar));
    let name = Value::Text("Bare".to_owned());
    let kind = Value::Choice("resin".to_owned());
    bench.run("profile.new", &[("kind", kind), ("name", name)]);

    bench
        .harness
        .get_by_role_and_label(Role::ComboBox, "Resin")
        .click();
    bench.harness.run();

    bench.harness.get_by_label("!");
    bench.harness.get_by_label(
        "Lacks Layer height, Exposure, Bottom exposure, Bottom lift distance stage 1, \
         Bottom lift speed stage 1, Bottom return speed stage 1, Normal lift distance stage 1, \
         Normal lift speed stage 1, Normal return speed stage 1",
    );
}

#[test]
fn the_closed_resin_box_marks_untested_start_values() {
    let mut bench = PanelBench::new(Box::new(Bar));
    start_grey(&mut bench);
    bench.harness.run();

    bench.harness.get_by_label("!").hover();
    bench.harness.run();

    let hint = "Start values, not tested";
    bench.harness.get_by_role_and_label(Role::Label, hint);
}

#[test]
fn confirming_all_ends_the_warning() {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    let mut bench = PanelBench::new(Box::new(window));
    start_grey(&mut bench);
    bench.harness.get_by_label("Grey").click();
    bench.harness.run();
    bench.harness.get_by_label("!").hover();
    bench.harness.run();
    let hint = "Start values, not tested";
    bench.harness.get_by_role_and_label(Role::Label, hint);

    bench.harness.get_by_label("Confirm all").click();
    bench.harness.run();
    bench.harness.get_by_label("Save").click();
    bench.harness.run();

    assert!(bench.harness.query_by_label("!").is_none());
    let library = bench.engine().library();
    assert!(
        library
            .get(Kind::Resin, "Grey")
            .unwrap()
            .to_check
            .is_empty()
    );
}

#[test]
fn each_printer_name_has_its_maker() {
    let folder = scratch_dir();
    let library = Library::open(&folder);
    for machine in library.all(Kind::Machine) {
        let shown = printer_name(&machine.name);
        let maker = maker(&machine.name).unwrap();
        assert!(shown.starts_with(maker), "{shown}");
        assert_eq!(shown.matches(maker).count(), 1, "{shown}");
    }
}

#[test]
fn a_model_that_loses_its_time_is_counted_in_the_bar() {
    let mut bench = PanelBench::new(Box::new(Bar));
    let model = bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 6.0]]]);
    let document = bench.engine().session().editor().document();
    let (plate, _) = slice_step(document).unwrap();
    let on_plate = |name: &str| {
        let name = Value::Text(name.to_owned());
        [("plate", Value::Ref(Some(plate))), ("name", name)]
    };
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("Grey".to_owned());
    bench.run("profile.new", &[("kind", resin()), ("name", name())]);
    let values = Value::Text(r#"{"exposure": 2.0}"#.to_owned());
    bench.run(
        "profile.set",
        &[("kind", resin()), ("name", name()), ("values", values)],
    );
    bench.run("plate.set_resin", &on_plate("Grey"));
    bench.run("plate.set_machine", &on_plate("Anycubic Photon Mono X 6Ks"));
    bench.harness.run();
    assert!(bench.harness.query_by_label_contains("unused").is_none());

    let time = Value::Number {
        value: 3.0,
        unit: vulcan_graph::Unit::Second,
    };
    let set = [
        ("objects", Value::RefList(vec![model])),
        ("name", Value::Text("exposure".to_owned())),
        ("value", time),
    ];
    bench.run("object.set", &set);
    bench.harness.run();
    let count = bench.harness.get_by_label("1 time unused");
    count.hover();
    bench.harness.run();
    let why = "This printer gives every part the same time.";
    assert!(bench.harness.query_by_label_contains(why).is_some());
}

#[test]
fn the_text_that_lists_the_kinds_of_file_names_crealitys() {
    let listed = ProfileText::NoMachineKinds.english();
    let machine = vulcan_profile::fields(Kind::Machine);
    let kind = machine
        .iter()
        .find(|field| field.def.name.as_str() == "file_type")
        .expect("a printer has a type of file");
    let ParamType::Choice { options } = &kind.def.ty else {
        panic!("the type of file is a choice");
    };
    for id in ["cxdlp", "cxdlpv4"] {
        let option = options.iter().find(|option| option.id == id);
        let option = option.unwrap_or_else(|| panic!("{id} cannot be chosen"));
        assert!(listed.contains(&option.label), "{listed}");
    }
}
