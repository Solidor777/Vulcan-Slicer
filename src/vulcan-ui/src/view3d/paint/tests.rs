// SPDX-License-Identifier: AGPL-3.0-only
use vulcan_graph::scene;

use super::super::tests::{paint_across, pick_tool, steps_of_kind, view_with_commands};
use crate::fixtures::PanelBench;
use vulcan_cmd::Value;
use vulcan_graph::ObjectId;

/// The number of steps of `model`.
fn steps(bench: &PanelBench, model: ObjectId) -> usize {
    let document = bench.engine().session().editor().document();
    scene::steps_of(document, model).len()
}

#[test]
fn paint_waits_for_its_target() {
    let (mut bench, ui_mod) = view_with_commands();
    let model = bench.import();
    bench.wait_for_steps();
    pick_tool(&mut bench, "paint");
    let steps_before = steps(&bench, model);

    paint_across(&mut bench, &ui_mod, model);
    let steps_after = steps(&bench, model);
    assert_eq!(steps_before, steps_after);

    bench.run(
        "view.paint_target",
        &[("target", Value::Choice("skin".to_owned()))],
    );
    paint_across(&mut bench, &ui_mod, model);
    assert_eq!(steps(&bench, model), steps_before + 1);
    assert_eq!(steps_of_kind(bench.engine(), model, scene::SKIN).len(), 1);
}
