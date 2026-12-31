// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the Steps panel.

use super::StepsPanel;
use crate::fixtures::PanelBench;

/// A narrow panel gives up its other columns before it cuts the name of a step.
#[test]
fn a_narrow_row_keeps_its_name() {
    let mut bench = PanelBench::new(Box::new(StepsPanel::default()));
    bench.harness.set_size(egui::vec2(230.0, 500.0));
    let model = bench.import();
    let models = vulcan_graph::Value::RefList(vec![model]);
    bench.run("support.add", &[("models", models)]);
    bench.wait_for_steps();
    bench.draw();

    let drawn: Vec<bool> = bench
        .harness
        .output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == "Supports" => Some(text.galley.elided),
            _ => None,
        })
        .collect();
    assert_eq!(drawn, [false]);
}
