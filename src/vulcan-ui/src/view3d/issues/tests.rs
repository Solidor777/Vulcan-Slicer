// SPDX-License-Identifier: AGPL-3.0-only
use eframe::egui::Pos2;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::checks::CheckState;
use vulcan_cmd::{IssueSize, Value};
use vulcan_graph::scene;

use super::*;
use crate::fixtures::{CUP, PanelBench};
use crate::view3d::tests::{graphics, look_from, on_screen, settle, view_with_commands};
use crate::view3d::{View3dUiMod, lock};

/// An issue of `kind` on `layer` with the box `around` and no shape.
fn issue(kind: IssueKind, layer: u32, around: Box3) -> Issue {
    Issue {
        key: format!("{kind:?}:{layer}"),
        kind,
        model: None,
        layers: Some(layer..layer + 1),
        layer: Some(layer),
        at: around.centre(),
        size: IssueSize::AreaMm2(1.0),
        strong: false,
        around,
        shape: None,
        hidden: false,
        fixes: Vec::new(),
    }
}

fn show_issues(bench: &mut PanelBench, on: bool) {
    let what = Value::Choice("issues".to_owned());
    bench.run("view.show", &[("what", what), ("on", Value::Bool(on))]);
    bench.draw();
}

/// The view from above over a cup whose issue is found and shown, the cup's key and where the
/// middle of its box is on the screen.
fn view_of_a_cup() -> (PanelBench, View3dUiMod, String, Pos2) {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    bench.import_boxes(&CUP);
    bench.pick_resin();
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the cup is found", |engine| {
        let list = engine.issues(plate);
        list.issues.iter().any(|issue| issue.kind == IssueKind::Cup)
    });
    bench.wait_for_steps();
    show_issues(&mut bench, true);
    look_from(&mut bench, "top");
    settle(&mut bench);
    let list = bench.engine().issues(plate);
    let cup = list
        .issues
        .iter()
        .find(|issue| issue.kind == IssueKind::Cup);
    let cup = cup.expect("the cup stays");
    let at = on_screen(&ui_mod, cup.around.centre());
    (bench, ui_mod, cup.key.clone(), at)
}

#[test]
fn the_box_is_never_thinner_than_its_least_size() {
    let point = DVec3::new(10.0, 20.0, 30.0);
    let around = Box3 {
        min: point,
        max: point,
    };

    let drawn = chosen_box(&issue(IssueKind::Island, 600, around), 0.05);

    let least = DVec3::new(SIDE_MM, SIDE_MM, UP_MM);
    assert!(drawn.min.abs_diff_eq(point - least, 1e-12), "{drawn:?}");
    assert!(drawn.max.abs_diff_eq(point + least, 1e-12), "{drawn:?}");
}

#[test]
fn ticks_of_one_point_show_the_strongest_kind() {
    let around = Box3 {
        min: DVec3::ZERO,
        max: DVec3::ONE,
    };
    let list = IssueList {
        state: CheckState::Ready,
        issues: vec![
            issue(IssueKind::Overhang, 1000, around),
            issue(IssueKind::Island, 1005, around),
            issue(IssueKind::Empty, 1009, around),
        ],
        unchecked: Vec::new(),
    };

    let ticks = ticks(&list, IssueView::default(), 3000, 300.0);

    assert_eq!(ticks, [(100.0, IssueKind::Island)]);
}

#[test]
fn a_click_on_an_issue_chooses_it() {
    let (mut bench, _ui_mod, cup, at) = view_of_a_cup();

    bench.harness.drag_at(at);
    bench.harness.step();
    bench.harness.drop_at(at);
    settle(&mut bench);

    assert_eq!(bench.engine().session().issue(), Some(cup.as_str()));
}

#[test]
fn switched_off_nothing_is_drawn() {
    let (mut bench, ui_mod, cup, _) = view_of_a_cup();
    bench.run("issue.go_to", &[("key", Value::Text(cup))]);
    bench.draw();
    let [findings, lines] = lock(&ui_mod.shared).issues_drawn;
    assert!(findings > 0 && lines == 12, "{findings} {lines}");

    show_issues(&mut bench, false);
    settle(&mut bench);

    assert_eq!(lock(&ui_mod.shared).issues_drawn, [0, 0]);
    assert!(bench.harness.query_by_label("Next issue").is_none());
}
