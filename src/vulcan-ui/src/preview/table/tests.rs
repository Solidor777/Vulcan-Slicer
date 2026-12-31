// SPDX-License-Identifier: AGPL-3.0-only

use egui_kittest::kittest::Queryable;
use vulcan_cmd::Mod;
use vulcan_cmd::slice::SliceState;
use vulcan_graph::Value;

use super::super::PreviewUiMod;
use super::super::summary::SummaryPanel;
use crate::fixtures::PanelBench;
use crate::panel_context::plate_of;

/// The Summary panel over a sliced box 10 mm each way, with its table on show.
fn table() -> PanelBench {
    let mods: Vec<Box<dyn Mod>> = vec![
        Box::new(PreviewUiMod),
        Box::new(crate::View3dUiMod::default()),
    ];
    let mut bench = PanelBench::with_mods(Box::<SummaryPanel>::default(), mods);
    bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]]]);
    bench.pick_resin();
    bench.run("slice.run", &[]);
    let plate = plate_of(bench.engine().session());
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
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
