// SPDX-License-Identifier: AGPL-3.0-only

use egui::accesskit::Toggled;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::checks::CheckState;
use vulcan_cmd::{Issue, IssueKind};
use vulcan_graph::scene::{SUPPORTS, steps_of};
use vulcan_graph::{ObjectId, Value};

use super::IssuesPanel;
use crate::fixtures::{CUP, PanelBench};
use crate::lists::is_kind;
use crate::panel_context::plate_of;

const EMPTY: &str = "Empty layers, -, Layers 1-100, 100";
const ISLAND: &str = "Island, solid, Layer 101, 50 mm²";

/// The panel over a tetrahedron that was lifted and has no supports, once it is checked: empty
/// layers below it and an island where it starts.
fn lifted() -> PanelBench {
    let mut bench = PanelBench::new(Box::<IssuesPanel>::default());
    let model = bench.import();
    bench.run("support.add", &[("models", Value::RefList(vec![model]))]);
    let step = supports_step(&bench, model);
    for number in 1..=5 {
        let settings = [
            ("step", Value::Ref(Some(step))),
            ("setting", Value::Text("rules".to_owned())),
            ("item", Value::Int(number)),
        ];
        bench.run("step.remove_item", &settings);
    }
    bench.wait_for_steps();
    bench.wait_until("the model is checked", |engine| {
        let list = engine.issues(plate_of(engine.session()));
        list.state == CheckState::Ready && !list.issues.is_empty()
    });
    bench
}

fn supports_step(bench: &PanelBench, model: ObjectId) -> ObjectId {
    let document = bench.engine().session().editor().document();
    let mut steps = steps_of(document, model).into_iter();
    steps
        .find(|&step| is_kind(document, step, SUPPORTS))
        .unwrap()
}

fn chosen(bench: &PanelBench) -> Option<IssueKind> {
    let engine = bench.engine();
    let list = engine.issues(plate_of(engine.session()));
    let key = engine.session().issue()?;
    let found = |issue: &&Issue| issue.key == key;
    list.issues.iter().find(found).map(|issue| issue.kind)
}

fn marked(bench: &PanelBench, row: &str) -> bool {
    let node = bench.harness.get_by_label(row);
    node.accesskit_node().toggled() == Some(Toggled::True)
}

#[test]
fn a_row_shows_kind_model_layers_and_size() {
    let bench = lifted();
    bench.harness.get_by_label(EMPTY);
    bench.harness.get_by_label(ISLAND);
    for cell in ["Island", "solid", "Layer 101", "50 mm²"] {
        assert!(bench.harness.query_by_label(cell).is_some(), "{cell}");
    }
}

#[test]
fn a_click_chooses_and_n_goes_on() {
    let mut bench = lifted();
    bench.harness.get_by_label(ISLAND).click();
    bench.draw();
    assert_eq!(chosen(&bench), Some(IssueKind::Island));
    assert!(marked(&bench, ISLAND));
    bench.harness.get_by_label("2 / 2");

    // What the key N runs.
    bench.run("issue.next", &[]);
    assert_eq!(chosen(&bench), Some(IssueKind::Empty));
    assert!(marked(&bench, EMPTY));
    bench.harness.get_by_label("1 / 2");
}

#[test]
fn hiding_one_leaves_the_rest_and_show_all_brings_it_back() {
    let mut bench = lifted();
    let hide = format!("Hide: {EMPTY}");
    let first = bench.harness.get_by_label(&hide);
    first.click();
    bench.draw();
    assert!(bench.harness.query_by_label(EMPTY).is_none());
    bench.harness.get_by_label(ISLAND);
    bench.harness.get_by_label("1 hidden");

    bench.harness.get_by_label("Show all").click();
    bench.draw();
    bench.harness.get_by_label(EMPTY);
    bench.harness.get_by_label(ISLAND);
    assert!(bench.harness.query_by_label("1 hidden").is_none());
}

#[test]
fn without_a_printer_the_panel_asks_for_one() {
    let bench = PanelBench::without_printer(Box::<IssuesPanel>::default());
    bench.harness.get_by_label("Choose a printer.");
    bench.harness.get_by_label("Choose printer");
}

#[test]
fn previous_and_next_follow_the_kind_and_the_order_shown() {
    let mut bench = lifted();
    let choice = |name: &str| Value::Choice(name.to_owned());
    // By layer the empty layers come first, by kind the island does.
    bench.run("issue.sort", &[("order", choice("kind"))]);
    bench.run("issue.next", &[]);
    assert_eq!(chosen(&bench), Some(IssueKind::Island));
    bench.harness.get_by_label("1 / 2");
    bench.harness.get_by_label("Next issue").click();
    bench.draw();
    assert_eq!(chosen(&bench), Some(IssueKind::Empty));
    bench.run("issue.show_kind", &[("kind", choice("island"))]);
    bench.harness.get_by_label("Previous issue").click();
    bench.draw();
    assert_eq!(chosen(&bench), Some(IssueKind::Island));
    bench.harness.get_by_label("1 / 1");
    assert!(bench.harness.query_by_label(EMPTY).is_none());
}

#[test]
fn a_cup_that_pulls_too_hard_is_marked_in_its_row() {
    let mut bench = PanelBench::new(Box::<IssuesPanel>::default());
    bench.pick_resin();
    bench.import_boxes(&CUP);
    bench.wait_until("the model is checked", |engine| {
        let list = engine.issues(plate_of(engine.session()));
        list.state == CheckState::Ready && !list.issues.is_empty()
    });
    let row = "Suction cup, boxes, Layers 41-200, 68 N, over the limit";
    bench.harness.get_by_label(row);
    bench.harness.get_by_label("68 N").hover();
    bench.draw();
    let help = "Pulls harder than your printer allows and can tear the print. \
                An estimate, not calibrated.";
    bench.harness.get_by_label(help);
}
