// SPDX-License-Identifier: AGPL-3.0-only

use egui_kittest::kittest::Queryable;
use vulcan_cmd::checks::CheckState;
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{IssueKind, Mod};
use vulcan_graph::{Value, scene};

use super::super::PreviewUiMod;
use super::super::summary::SummaryPanel;
use crate::fixtures::{CUP, PanelBench};
use crate::panel_context::plate_of;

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
