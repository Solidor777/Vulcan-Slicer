// SPDX-License-Identifier: AGPL-3.0-only

use egui_kittest::kittest::Queryable;
use glam::DVec3;
use vulcan_graph::project::value_to_json;
use vulcan_graph::scene::{EDIT_SUPPORTS, steps_of};
use vulcan_graph::{Item, Value, built_in_name};

use super::EditsView;
use crate::fixtures::PanelBench;
use crate::lists::is_kind;
use crate::support::asked_re_place;
use crate::view3d::View3dUiMod;

#[test]
fn a_moved_fin_is_chosen_where_it_stands_after_it_was_moved_again() {
    let view3d = Box::new(View3dUiMod::default());
    let mut bench = PanelBench::with_mods(Box::new(EditsView), vec![view3d]);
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
    // The two ends of a fin along the bottom face at `y`.
    let ends = |y: f64| {
        [1.0, 5.0].map(|x| {
            let spot = Value::Spot {
                at: DVec3::new(x, y, 0.0),
                facing: DVec3::NEG_Z,
                origin: 0,
            };
            value_to_json(&spot)
        })
    };
    let [first, second] = ends(2.0);
    let [to_first, to_second] = ends(3.0);
    let [again_first, again_second] = ends(2.5);
    for (kind, values) in [
        (
            "add_fin",
            serde_json::json!({ "first": first, "second": second }),
        ),
        (
            "move_fin",
            serde_json::json!({
                "first": first, "second": second,
                "to_first": to_first, "to_second": to_second,
            }),
        ),
        (
            "move_fin",
            serde_json::json!({
                "first": to_first, "second": to_second,
                "to_first": again_first, "to_second": again_second,
            }),
        ),
    ] {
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

    let first_move = bench.harness.get_all_by_label("Move fin").next();
    first_move.expect("the list has the moves").click();
    bench.draw();

    let chosen = bench.engine().session().supports().fins.clone();
    let across: Vec<[f64; 2]> = chosen.iter().map(|fin| fin.map(|end| end.at.y)).collect();
    assert_eq!(across, [[2.5, 2.5]]);
}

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

#[test]
fn a_drawn_fin_that_lost_an_end_can_be_put_back() {
    // Asking for a new place also chooses a tool of the 3D view.
    let view3d = Box::new(View3dUiMod::default());
    let mut bench = PanelBench::with_mods(Box::new(EditsView), vec![view3d]);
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
    // A fin whose second end is beside the bottom face.
    let values = serde_json::json!({
        "first": value_to_json(&spot(DVec3::new(1.0, 2.0, 0.0))),
        "second": value_to_json(&spot(DVec3::new(30.0, 2.0, 0.0))),
    });
    bench.run(
        "step.add_item",
        &[
            ("step", Value::Ref(Some(step))),
            ("setting", Value::Text("edits".to_owned())),
            ("kind", Value::Text("add_fin".to_owned())),
            ("values", Value::Text(values.to_string())),
        ],
    );
    bench.wait_for_steps();
    bench.harness.get_by_label("Draw fin 1: 1 of 2 lost");

    bench.harness.get_by_label("Re-place edit 1").click();
    bench.draw();
    let asked = asked_re_place(&bench.harness.ctx).unwrap();
    // The new place is clicked on the model, not on a support.
    assert!(!asked.on_support);
    bench.run(
        "support.re_place",
        &[
            ("step", Value::Ref(Some(asked.step))),
            ("item", Value::Int(i64::from(asked.item))),
            ("spot", spot(DVec3::new(6.0, 2.0, 0.0))),
        ],
    );
    bench.wait_for_steps();

    bench.harness.get_by_label("Draw fin 1").click();
    bench.draw();
    assert_eq!(bench.engine().session().supports().fins.len(), 1);
}
