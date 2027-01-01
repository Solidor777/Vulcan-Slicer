// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::Arc;

use eframe::egui;
use egui_kittest::kittest::{NodeT, Queryable};
use glam::DVec3;
use vulcan_cmd::checks::CheckState;
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{IssueKind, JobState, Mod};
use vulcan_graph::{Unit, Value, built_in_name, scene};
use vulcan_profile::Profile;

use super::super::PreviewUiMod;
use super::super::summary::SummaryPanel;
use super::text;
use crate::fixtures::{CUP, PanelBench};
use crate::panel_context::plate_of;
use crate::strings::Strings;

/// The Summary panel over `boxes`, sliced.
fn sliced(boxes: &[[[f32; 3]; 2]]) -> PanelBench {
    let mods: Vec<Box<dyn Mod>> = vec![
        Box::new(PreviewUiMod),
        Box::new(crate::View3dUiMod::default()),
    ];
    let mut bench = PanelBench::with_mods(Box::<SummaryPanel>::default(), mods);
    bench.import_boxes(boxes);
    bench.pick_resin();
    bench.run("slice.run", &[]);
    let plate = plate_of(bench.engine().session());
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    bench
}

/// The Summary panel over a sliced box 10 mm each way, with its table on show.
fn table() -> PanelBench {
    let mut bench = sliced(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]]]);
    let page = Value::Choice("table".to_owned());
    bench.run("preview.summary_shows", &[("page", page)]);
    bench
}

#[test]
fn a_row_click_goes_to_its_layer() {
    let mut bench = table();
    bench.harness.get_by_label_contains("Layer 4:").click();
    bench.draw();
    assert_eq!(bench.engine().session().view_state().layer, 3);
}

#[test]
fn a_cup_leads_to_its_height_in_an_outdated_slice() {
    let mut bench = sliced(&CUP);
    let plate = plate_of(bench.engine().session());
    let height = [
        ("step", Value::Ref(Some(bench.first_of(scene::SLICE)))),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &height);
    bench.wait_until("the layers are checked again", |engine| {
        engine.is_settled() && engine.issues(plate).state == CheckState::Ready
    });
    bench.draw();
    let list = bench.engine().issues(plate);
    let cup = list
        .issues
        .iter()
        .find(|issue| issue.kind == IssueKind::Cup);
    let counted = cup.and_then(|cup| cup.layer).expect("a cup has a layer");
    // The check counts layers of 0.1 mm, the slice that is shown layers of 0.05 mm: its two
    // layers at that height meet at the middle of the one counted, and the upper one is shown.
    let shown = counted * 2 + 1;
    let line = format!("cup at layer {}", shown + 1);
    let line = bench.harness.get_by_label_contains(&line).rect();
    let show = bench
        .harness
        .query_all_by_label("Show")
        .find(|button| button.rect().y_range().contains(line.center().y));
    show.expect("the line has a button").click();
    bench.draw();
    assert_eq!(bench.engine().session().view_state().layer, shown);
}

/// Sets the slice setting `name` and slices again.
fn slice_with(bench: &mut PanelBench, settings: &[(&str, Value)]) {
    let step = bench.first_of(scene::SLICE);
    for (name, value) in settings {
        let set = [
            ("step", Value::Ref(Some(step))),
            ("name", Value::Text((*name).to_owned())),
            ("value", value.clone()),
        ];
        bench.run("step.set", &set);
    }
    bench.run("slice.run", &[]);
    let plate = plate_of(bench.engine().session());
    bench.wait_until("the plate is sliced again", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    bench.draw();
}

#[test]
fn a_lift_that_differs_has_a_column_and_one_that_does_not_is_told_once() {
    let mut bench = table();
    // A print file needs the exposures and the movement, which a new profile leaves at 0.
    let second = |value| Value::Number {
        value,
        unit: Unit::Second,
    };
    let speed = Value::Number {
        value: 2.0,
        unit: Unit::MillimetrePerSecond,
    };
    let settings = [
        ("bottom_layers", Value::Int(2)),
        ("exposure", second(2.0)),
        ("bottom_exposure", second(30.0)),
        ("bottom_lift_1", Value::mm(8.0)),
        ("normal_lift_1", Value::mm(6.0)),
        ("bottom_lift_1_speed", speed.clone()),
        ("normal_lift_1_speed", speed.clone()),
        ("bottom_return_1_speed", speed.clone()),
        ("normal_return_1_speed", speed),
    ];

    // Wide enough that no column is past the edge.
    bench.harness.set_size(egui::vec2(2000.0, 700.0));
    slice_with(&mut bench, &settings);

    bench.harness.get_by_label("Lift distance stage 1");
    assert!(bench.harness.query_by_label("Lift speed stage 1").is_none());
    bench.harness.get_by_label("Same on every layer:");
    bench.harness.get_by_label("Lift speed stage 1 2.00 mm/s");
    for (row, lift) in [("Layer 2:", "8.00 mm"), ("Layer 3:", "6.00 mm")] {
        let row = bench.harness.get_by_label_contains(row);
        let told = row.accesskit_node().label().unwrap();
        assert!(told.contains(lift), "{told}");
    }
}

#[test]
fn a_height_shows_its_third_decimal() {
    let mut bench = table();

    slice_with(&mut bench, &[("layer_height", Value::mm(0.025))]);

    bench.harness.get_by_label_contains("Layer 5: 0.125 mm");
}

#[test]
fn a_layer_lit_twice_shows_both_times() {
    let mut bench = table();
    let seconds = |value| Value::Number {
        value,
        unit: Unit::Second,
    };
    let spot = Value::Spot {
        at: DVec3::new(5.0, 5.0, 0.0),
        facing: -DVec3::Z,
        origin: 0,
    };
    let model = Value::Ref(Some(bench.first_of(scene::MODEL)));
    bench.run("support.place", &[("model", model), ("spot", spot)]);
    // A slice begun before the support stands would be stopped by it.
    bench.wait_until("the support is placed", |engine| {
        let mut jobs = engine.jobs().iter();
        !jobs.any(|job| job.state == JobState::Running)
    });
    bench.wait_for_steps();

    let speed = Value::Number {
        value: 2.0,
        unit: Unit::MillimetrePerSecond,
    };
    slice_with(
        &mut bench,
        &[
            ("bottom_exposure", seconds(30.0)),
            ("bottom_lift_1", Value::mm(8.0)),
            ("normal_lift_1", Value::mm(6.0)),
            ("bottom_lift_1_speed", speed.clone()),
            ("normal_lift_1_speed", speed.clone()),
            ("bottom_return_1_speed", speed.clone()),
            ("normal_return_1_speed", speed),
            ("bottom_layers", Value::Int(1)),
            ("transition_layers", Value::Int(0)),
            ("exposure", seconds(2.0)),
            ("support_exposure", seconds(2.25)),
        ],
    );

    let row = bench.harness.get_by_label_contains("Layer 4:");
    let told = row.accesskit_node().label().unwrap();
    assert!(told.contains("2.0 + 0.25 s"), "{told}");

    let strings = Strings::new(Arc::clone(bench.engine().session().registry()));
    let plate = plate_of(bench.engine().session());
    let copied = text(&strings, &bench.engine().slice(plate));
    let row = copied.lines().nth(4).unwrap();
    assert_eq!(row.split('\t').nth(5), Some("2.0 + 0.25"), "{row}");
}

#[test]
fn a_layer_with_darker_parts_shows_their_time_too() {
    let mut bench = sliced(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 6.0]]]);
    let low = bench.import_boxes(&[[[20.0, 0.0, 0.0], [30.0, 10.0, 1.0]]]);
    let plate = plate_of(bench.engine().session());
    let document = bench.engine().session().editor().document();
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
    let seconds = |value| Value::Number {
        value,
        unit: Unit::Second,
    };
    for (object, setting, value) in [
        (plate, "machine", Value::Text(machine.to_text())),
        (low, "exposure", seconds(1.0)),
    ] {
        let set = [
            ("objects", Value::RefList(vec![object])),
            ("name", Value::Text(setting.to_owned())),
            ("value", value),
        ];
        bench.run("object.set", &set);
    }
    let speed = Value::Number {
        value: 2.0,
        unit: Unit::MillimetrePerSecond,
    };
    slice_with(
        &mut bench,
        &[
            ("bottom_exposure", seconds(30.0)),
            ("bottom_lift_1", Value::mm(8.0)),
            ("normal_lift_1", Value::mm(6.0)),
            ("bottom_lift_1_speed", speed.clone()),
            ("normal_lift_1_speed", speed.clone()),
            ("bottom_return_1_speed", speed.clone()),
            ("normal_return_1_speed", speed),
            ("bottom_layers", Value::Int(1)),
            ("transition_layers", Value::Int(0)),
            ("exposure", seconds(2.0)),
        ],
    );
    let page = Value::Choice("table".to_owned());
    bench.run("preview.summary_shows", &[("page", page)]);
    bench.draw();

    let info = bench.engine().slice(plate);
    let darker = super::super::lit_seconds(info.slice_exposures[1].seconds);
    let strings = Strings::new(Arc::clone(bench.engine().session().registry()));
    let copied = text(&strings, &info);
    let exposure = |line: usize| copied.lines().nth(line).unwrap().split('\t').nth(5);
    // Layer 10 holds both boxes, layer 60 the tall one alone.
    assert_eq!(exposure(10), Some(format!("2.0 / {darker}").as_str()));
    assert_eq!(exposure(60), Some("2.0"));
    let row = bench.harness.get_by_label_contains("Layer 10:");
    let told = row.accesskit_node().label().unwrap();
    assert!(told.contains(&format!("2.0 / {darker} s")), "{told}");
}
