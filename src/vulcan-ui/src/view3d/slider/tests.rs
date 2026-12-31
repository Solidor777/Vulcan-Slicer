// SPDX-License-Identifier: AGPL-3.0-only
use eframe::egui::Pos2;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::Value;
use vulcan_cmd::slice::SliceState;
use vulcan_graph::scene;
use vulcan_render::CutPlane;

use super::super::tests::view_with_commands;
use super::super::{View3dUiMod, lock};
use crate::fixtures::PanelBench;

/// The view in Preview over a box 10 mm high, sliced in layers of 0.05 mm, so in 200 layers.
fn preview() -> (PanelBench, View3dUiMod) {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]]]);
    bench.pick_resin();
    ui_mod.set_in_preview(true);
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the layers are counted", |engine| {
        engine.slice(plate).layers == 200
    });
    bench.draw();
    (bench, ui_mod)
}

/// The layer shown and the lowest layer shown.
fn shown(bench: &PanelBench) -> (u32, Option<u32>) {
    let view = bench.engine().session().view_state();
    (view.layer, view.layer_from)
}

fn range(bench: &mut PanelBench, from: u32, to: u32) {
    let from = Value::List(vec![Value::Int(from.into())]);
    bench.run(
        "view.layer_range",
        &[("from", from), ("to", Value::Int(to.into()))],
    );
    bench.draw();
}

/// Where layer `layer` of the 200 is on the track, which lies between the two boxes.
fn on_track(bench: &PanelBench, layer: u32) -> Pos2 {
    let top = bench.harness.get_by_label("Layer").rect();
    let bottom = bench.harness.get_by_label("From layer").rect();
    let gap = 3.0;
    let (top_y, bottom_y) = (top.bottom() + gap, bottom.top() - gap);
    let y = bottom_y - (bottom_y - top_y) * (layer as f32 + 0.5) / 200.0;
    Pos2::new(top.center().x, y)
}

fn drag(bench: &mut PanelBench, from: Pos2, to: Pos2) {
    bench.harness.drag_at(from);
    bench.harness.step();
    bench.harness.hover_at(to);
    bench.harness.step();
    bench.harness.drop_at(to);
    bench.draw();
}

/// The plane that cuts the picture drawn last.
fn plane(ui_mod: &View3dUiMod) -> CutPlane {
    let cut = lock(&ui_mod.shared).drawn.and_then(|(.., cut)| cut);
    cut.expect("the view is cut in Preview")
}

#[test]
fn preview_opens_at_the_middle_layer() {
    let (bench, _ui_mod) = preview();

    assert_eq!(shown(&bench), (100, None));
}

#[test]
fn a_chosen_layer_stays_after_a_new_slice() {
    let (mut bench, _ui_mod) = preview();
    let plate = bench.first_of(scene::PLATE);
    bench.run("view.layer", &[("layer", Value::Int(30))]);
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    bench.draw();
    assert_eq!(shown(&bench), (30, None));

    // Layers twice as high make half as many, and the layer shown is one of them.
    let step = Value::Ref(Some(bench.first_of(scene::SLICE)));
    let height = [
        ("step", step),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &height);
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced anew", |engine| {
        let slice = engine.slice(plate);
        slice.state == SliceState::Ready && slice.layers == 100
    });
    bench.draw();
    assert_eq!(shown(&bench), (30, None));

    bench.run("view.layer", &[("layer", Value::Int(150))]);
    bench.draw();
    assert_eq!(shown(&bench), (99, None));
}

#[test]
fn a_range_shows_only_its_layers() {
    let (mut bench, ui_mod) = preview();

    range(&mut bench, 10, 19);

    let cut = plane(&ui_mod);
    let slab_mm = cut.slab_mm.expect("a range is a slab");
    assert!((slab_mm - 0.5).abs() < 1e-9, "{slab_mm}");
    assert!((cut.at.z - 20.0 * 0.05).abs() < 1e-9, "{}", cut.at.z);
}

#[test]
fn the_lower_end_stops_at_the_upper() {
    let (mut bench, _ui_mod) = preview();

    // The lower knob, drawn from the bottom of the track past the upper one.
    let (from, to) = (on_track(&bench, 0), on_track(&bench, 190));
    drag(&mut bench, from, to);
    assert_eq!(shown(&bench), (100, Some(100)));

    // A layer below the lower end takes it along.
    bench.run("view.layer", &[("layer", Value::Int(60))]);
    assert_eq!(shown(&bench), (60, Some(60)));
}

#[test]
fn both_knobs_of_the_layer_slider_have_names() {
    let (bench, _ui_mod) = preview();

    bench.harness.get_by_label("Layer knob");
    bench.harness.get_by_label("From layer knob");
}
