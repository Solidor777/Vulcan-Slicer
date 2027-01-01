// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the summary panel, driven through one panel over a real engine.

use egui_kittest::kittest::Queryable;
use vulcan_cmd::engine::Engine;
use vulcan_cmd::slice::SliceState;
use vulcan_graph::{ObjectId, Unit, Value};

use super::SummaryPanel;
use crate::fixtures::PanelBench;
use crate::properties::slice_step;

/// Sets the setting `name` of the Slice step `step` to `value`.
fn set(bench: &mut PanelBench, step: ObjectId, name: &str, value: Value) {
    let target = ("step", Value::Ref(Some(step)));
    let name = ("name", Value::Text(name.to_owned()));
    bench.run("step.set", &[target, name, ("value", value)]);
}

fn price(value: f64) -> Value {
    Value::Number {
        value,
        unit: Unit::MoneyPerLitre,
    }
}

/// A panel over the sliced plate of a slab of 20 ml, on a printer that is to see no pull over
/// `limit_n` newtons, and the Slice step.
fn sliced(limit_n: u32) -> (PanelBench, ObjectId) {
    let mut bench = PanelBench::new(Box::<SummaryPanel>::default());
    bench.import_boxes(&[[[0.0; 3], [100.0, 100.0, 2.0]]]);
    bench.pick_resin();
    let values = format!(r#"{{"peel_limit": {limit_n}}}"#);
    bench.run(
        "profile.set",
        &[
            ("kind", Value::Choice("machine".to_owned())),
            ("name", Value::Text(vulcan_profile::photon_p1_max().name)),
            ("values", Value::Text(values)),
        ],
    );
    bench.wait_for_steps();
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine: &Engine| {
        let document = engine.session().editor().document();
        let plate = vulcan_cmd::plate::first_plate(document);
        engine.slice(plate).state == SliceState::Ready
    });
    let (_, step) = slice_step(bench.engine().session().editor().document()).unwrap();
    (bench, step)
}

#[test]
fn a_pull_over_the_limit_names_it() {
    let (bench, _) = sliced(5);
    let over = "Peak peel: 98 N, limit 5 N, layer 1";
    assert!(bench.harness.query_by_label(over).is_some());

    let (bench, _) = sliced(500);
    let under = "Peak peel: 98 N, layer 1";
    assert!(bench.harness.query_by_label(under).is_some());
}

#[test]
fn a_price_is_shown_only_when_there_is_one() {
    let (mut bench, step) = sliced(500);
    assert!(bench.harness.query_by_label_contains("Price").is_none());
    set(&mut bench, step, "price", price(50.0));
    assert!(bench.harness.query_by_label("Price: 1.00").is_some());
}
