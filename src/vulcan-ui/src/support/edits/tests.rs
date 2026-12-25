// SPDX-License-Identifier: AGPL-3.0-only

use egui_kittest::kittest::Queryable;
use glam::DVec3;
use vulcan_graph::project::value_to_json;
use vulcan_graph::scene::{EDIT_SUPPORTS, steps_of};
use vulcan_graph::{Item, Value, built_in_name};

use super::EditsView;
use crate::fixtures::PanelBench;
use crate::lists::is_kind;

#[test]
fn a_lost_edit_comes_first_and_can_be_removed() {
    let mut bench = PanelBench::new(Box::new(EditsView));
    let model = bench.import();
    bench.run("support.add", &[("models", Value::RefList(vec![model]))]);
    bench.run(
        "step.add",
        &[
            ("model", Value::Ref(Some(model))),
            ("kind", Value::Text(EDIT_SUPPORTS.to_owned())),
        ],
    );
    let document = bench.engine().session().editor().document();
    let step = steps_of(document, model)
        .into_iter()
        .find(|&step| is_kind(document, step, EDIT_SUPPORTS))
        .unwrap();
    let spot = |at: DVec3| Value::Spot {
        at,
        facing: DVec3::NEG_Z,
        origin: 0,
    };
    // A support on the bottom face, then the removal of one that is nowhere.
    let added = serde_json::json!({ "spot": value_to_json(&spot(DVec3::new(2.0, 2.0, 0.0))) });
    let gone = Value::List(vec![spot(DVec3::splat(50.0))]);
    let removed = serde_json::json!({ "spots": value_to_json(&gone) });
    for (kind, values) in [("add", added), ("remove", removed)] {
        bench.run(
            "step.add_item",
            &[
                ("step", Value::Ref(Some(step))),
                ("setting", Value::Text("edits".to_owned())),
                ("kind", Value::Text(kind.to_owned())),
                ("values", Value::Text(values.to_string())),
            ],
        );
    }
    bench.wait_for_steps();

    let top = |label: &str| bench.harness.get_by_label(label).rect().top();
    assert!(top("Edit 2 on") < top("Edit 1 on"));
    bench.harness.get_by_label("Remove edit 2").click();
    bench.draw();
    bench.wait_for_steps();

    let document = bench.engine().session().editor().document();
    let held = document
        .object(step)
        .unwrap()
        .value(&built_in_name("edits"));
    let Some(Value::Items(edits)) = held else {
        panic!("an Edit supports step has edits");
    };
    let numbers: Vec<u32> = edits.iter().map(|edit: &Item| edit.number).collect();
    assert_eq!(numbers, [1]);
}
