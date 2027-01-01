// SPDX-License-Identifier: AGPL-3.0-only
use eframe::egui::{Pos2, Rect};
use egui_kittest::kittest::{NodeT, Queryable};
use glam::{DMat3, DVec2};
use vulcan_cmd::checks::CheckState;
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{IssueSize, LayerHeights, Value};
use vulcan_graph::{KindId, scene};
use vulcan_render::{Gizmo, GizmoMode, GizmoSnap, Palette};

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
fn every_cup_and_trap_but_the_chosen_one_has_a_box_with_a_cross() {
    let around = Box3 {
        min: DVec3::ZERO,
        max: DVec3::ONE,
    };
    let rows = [
        issue(IssueKind::Island, 10, around),
        issue(IssueKind::Cup, 20, around),
        issue(IssueKind::Trap, 30, around),
    ];
    let ctx = eframe::egui::Context::default();
    let count = |chosen: Option<&str>| hollow_lines(&ctx, &rows, chosen, 0.05).count();

    // Twelve edges and three lines across.
    assert_eq!(count(None), 2 * 15);
    assert_eq!(count(Some(&rows[1].key)), 15);
}

#[test]
fn ticks_of_one_point_show_the_strongest_kind() {
    let around = Box3 {
        min: DVec3::ZERO,
        max: DVec3::ONE,
    };
    let rows = [
        issue(IssueKind::Overhang, 1000, around),
        issue(IssueKind::Island, 1005, around),
        issue(IssueKind::Empty, 1009, around),
    ];

    let ticks = ticks(&rows, LayerHeights::default(), 3000, 300.0);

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
fn switched_off_only_the_chosen_issue_is_drawn() {
    let (mut bench, ui_mod, cup, _) = view_of_a_cup();
    show_issues(&mut bench, false);
    settle(&mut bench);
    assert_eq!(lock(&ui_mod.shared).issues_drawn, [0, 0]);
    assert!(bench.harness.query_by_label("Next issue").is_none());

    bench.run("issue.go_to", &[("key", Value::Text(cup))]);
    settle(&mut bench);

    // Only the chosen issue is marked: its shape, the twelve edges of its box and its bar.
    assert_eq!(lock(&ui_mod.shared).issues_drawn, [1, 12]);
    bench.harness.get_by_label("Next issue");
}

#[test]
fn over_a_colour_view_only_the_chosen_issue_has_its_shape() {
    let (mut bench, ui_mod, cup, _) = view_of_a_cup();
    assert!(lock(&ui_mod.shared).issues_drawn[0] > 0);

    let choice = Value::Choice("overhang".to_owned());
    bench.run("view.colours", &[("colours", choice)]);
    settle(&mut bench);
    assert_eq!(lock(&ui_mod.shared).issues_drawn[0], 0);

    bench.run("issue.go_to", &[("key", Value::Text(cup))]);
    settle(&mut bench);
    assert_eq!(lock(&ui_mod.shared).issues_drawn[0], 1);
}

#[test]
fn the_issue_bar_closes() {
    let (mut bench, _ui_mod, cup, _) = view_of_a_cup();
    bench.run("issue.go_to", &[("key", Value::Text(cup))]);
    settle(&mut bench);

    bench.harness.get_by_label("Close").click();
    settle(&mut bench);

    assert_eq!(bench.engine().session().issue(), None);
    assert!(bench.harness.query_by_label("Close").is_none());
    assert!(bench.harness.query_by_label("Next issue").is_none());
}

#[test]
fn the_bar_of_the_chosen_issue_leaves_the_layer_slider_in_its_place() {
    let (mut bench, ui_mod, cup, _) = view_of_a_cup();
    ui_mod.set_in_preview(true);
    settle(&mut bench);
    let before = bench.harness.get_by_label("Layer").rect();

    bench.run("issue.go_to", &[("key", Value::Text(cup))]);
    settle(&mut bench);

    bench.harness.get_by_label("Next issue");
    assert_eq!(bench.harness.get_by_label("Layer").rect(), before);
}

#[test]
fn a_click_on_a_mark_seen_through_a_model_chooses_its_issue() {
    let (mut bench, ui_mod, cup, _) = view_of_a_cup();
    // From below, the floor of the cup is in front of the finding in it.
    look_from(&mut bench, "bottom");
    settle(&mut bench);
    let list = bench.engine().issues(bench.first_of(scene::PLATE));
    let around = list.issues.iter().find(|issue| issue.key == cup);
    let at = on_screen(&ui_mod, around.expect("the cup stays").around.centre());

    bench.harness.drag_at(at);
    bench.harness.step();
    bench.harness.drop_at(at);
    settle(&mut bench);

    assert_eq!(bench.engine().session().issue(), Some(cup.as_str()));
}

#[test]
fn a_slice_out_of_date_in_its_layer_height_is_walked_at_its_own_heights() {
    let (mut bench, ui_mod, _, _) = view_of_a_cup();
    let plate = bench.first_of(scene::PLATE);
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    let step = Value::Ref(Some(bench.first_of(scene::SLICE)));
    let height = [
        ("step", step),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &height);
    bench.wait_until("the cup is found anew", |engine| {
        let list = engine.issues(plate);
        list.state == CheckState::Ready
            && list.issues.iter().any(|issue| issue.kind == IssueKind::Cup)
    });
    bench.wait_for_steps();
    ui_mod.set_in_preview(true);
    settle(&mut bench);
    let list = bench.engine().issues(plate);
    let cup = list
        .issues
        .iter()
        .find(|issue| issue.kind == IssueKind::Cup);
    let cup = cup.expect("the cup stays");

    bench.run("issue.go_to", &[("key", Value::Text(cup.key.clone()))]);
    settle(&mut bench);

    // The check counts layers of 0.1 mm, the slice that is shown layers of 0.05 mm.
    let layer = bench.engine().session().view_state().layer;
    let counted = cup.layer.expect("a cup has a layer");
    let shown_mm = (f64::from(layer) + 0.5) * 0.05;
    let found_mm = (f64::from(counted) + 0.5) * 0.1;
    assert!((shown_mm - found_mm).abs() < 0.05, "{layer} {counted}");

    // The tick at that layer says the same height.
    let height = format!("{:.2} mm, layer {}", f64::from(layer + 1) * 0.05, layer + 1);
    let below_box = bench.harness.get_by_label("Layer").rect().center_bottom();
    let mut told = Vec::new();
    for down in (0..700).step_by(3) {
        let at = below_box + eframe::egui::vec2(0.0, down as f32);
        bench.harness.hover_at(at);
        bench.draw();
        let ticks = bench.harness.query_all_by_label_contains(" mm, layer ");
        told.extend(ticks.filter_map(|tick| tick.accesskit_node().value()));
        if told.iter().any(|text| text.starts_with(&height)) {
            break;
        }
    }
    assert!(
        told.iter().any(|text| text.starts_with(&height)),
        "{height}: {told:?}"
    );
}

#[test]
fn the_bar_of_the_chosen_issue_covers_no_handle() {
    let (mut bench, ui_mod, cup, _) = view_of_a_cup();
    let kind = KindId::parse(scene::MODEL).unwrap();
    let document = bench.engine().session().editor().document();
    let model = document.objects_of_kind(&kind).next().unwrap().id();
    let objects = Value::RefList(vec![model]);
    bench.run("select.set", &[("objects", objects)]);
    bench.run("view.tool", &[("tool", Value::Choice("turn".to_owned()))]);
    bench.run("issue.go_to", &[("key", Value::Text(cup))]);
    settle(&mut bench);
    // From afar the box of the issue is smaller than the handles, which reach below it.
    let middle = lock(&ui_mod.shared)
        .drawn
        .expect("a view is drawn")
        .1
        .center();
    bench.harness.hover_at(middle);
    for _ in 0..12 {
        bench.harness.event(eframe::egui::Event::MouseWheel {
            unit: eframe::egui::MouseWheelUnit::Line,
            delta: eframe::egui::vec2(0.0, -3.0),
            phase: eframe::egui::TouchPhase::Move,
            modifiers: eframe::egui::Modifiers::NONE,
            source: eframe::egui::MouseWheelSource::Unknown,
        });
        bench.harness.step();
    }
    settle(&mut bench);

    let (camera, rect, _) = lock(&ui_mod.shared).drawn.expect("a view is drawn");
    let size = DVec2::new(rect.width().into(), rect.height().into());
    let gizmo = Gizmo {
        mode: GizmoMode::Turn,
        centre: bench.engine().world_box(model).unwrap().centre(),
        axes: DMat3::IDENTITY,
        snap: GizmoSnap::default(),
    };
    let handles = gizmo.drawing(&camera, size, None, &Palette::PRINT);
    let bar = ["Previous issue", "Next issue", "Close"]
        .map(|label| bench.harness.get_by_label(label).rect())
        .into_iter()
        .reduce(Rect::union)
        .unwrap();
    for line in handles.lines {
        for point in [line.from, line.to] {
            let at = camera.project(point, size).unwrap();
            let at = rect.min + eframe::egui::vec2(at.x as f32, at.y as f32);
            assert!(!bar.contains(at), "{bar:?} covers a handle at {at:?}");
        }
    }
}

#[test]
fn the_height_beside_the_slider_shows_its_third_decimal() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import_boxes(&CUP);
    bench.pick_resin();
    let height = [
        ("step", Value::Ref(Some(bench.first_of(scene::SLICE)))),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.025)),
    ];
    bench.run("step.set", &height);
    ui_mod.set_in_preview(true);
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the layers are counted", |engine| {
        engine.slice(plate).layers > 0 && engine.slice(plate).layer_mm == 0.025
    });

    bench.run("view.layer", &[("layer", Value::Int(4))]);
    settle(&mut bench);

    bench.harness.get_by_label_contains("0.125 mm");
}
