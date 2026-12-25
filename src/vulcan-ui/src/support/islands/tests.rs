// SPDX-License-Identifier: AGPL-3.0-only

use egui_kittest::kittest::Queryable;
use vulcan_cmd::checks::CheckState;
use vulcan_graph::Value;
use vulcan_graph::scene::{SUPPORTS, steps_of};

use super::IslandsView;
use crate::fixtures::PanelBench;
use crate::lists::is_kind;

#[test]
fn go_to_brings_the_island_into_view() {
    let mut bench = PanelBench::new(Box::new(IslandsView));
    let model = bench.import();
    bench.run("support.add", &[("models", Value::RefList(vec![model]))]);
    let document = bench.engine().session().editor().document();
    let step = steps_of(document, model)
        .into_iter()
        .find(|&step| is_kind(document, step, SUPPORTS))
        .unwrap();
    // Without rules nothing holds the lifted model.
    for item in 1..=5 {
        bench.run(
            "step.remove_item",
            &[
                ("step", Value::Ref(Some(step))),
                ("setting", Value::Text("rules".to_owned())),
                ("item", Value::Int(item)),
            ],
        );
    }
    bench.wait_for_steps();
    bench.wait_until("the layers are checked", |engine| {
        let checks = engine.checks(model);
        checks.is_some_and(|checks| checks.state == CheckState::Ready)
    });
    let at = bench.engine().checks(model).unwrap().islands[0].at;

    bench.harness.get_by_label("Go to").click();
    bench.draw();

    let view = bench.engine().session().view_state();
    assert_eq!(view.cameras[&view.active].target, at);
}
