// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::Arc;

use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::engine::Engine;
use vulcan_cmd::slice::{SliceState, SlicedBody};
use vulcan_cmd::{Mod, Value};
use vulcan_graph::scene;
use vulcan_render::Detail;

use super::super::View3dUiMod;
use super::super::view::View3dView;
use crate::fixtures::PanelBench;
use crate::view3d::lock;
use crate::view3d::tests::{graphics, settle, view_with_commands};

#[test]
fn before_a_slice_the_sliced_layers_are_grey_and_say_why() {
    let ui_mod = View3dUiMod::default();
    let view = View3dView::new(Arc::clone(&ui_mod.shared));
    let mods: Vec<Box<dyn Mod>> = vec![Box::new(ui_mod)];
    let mut bench = PanelBench::with_mods(Box::new(view), mods);
    bench.import_boxes(&[[[0.0, 0.0, 0.0], [20.0, 20.0, 2.0]]]);
    bench.pick_resin();

    bench.harness.get_by_label("Look").click();
    bench.draw();
    let entry = bench.harness.get_by_label("Sliced layers");
    assert!(entry.accesskit_node().is_disabled());
    entry.hover();
    bench.draw();
    bench.harness.get_by_label("Slice first.");
}

fn choose(bench: &mut PanelBench, command: &str, setting: &str, choice: &str) {
    let choice = Value::Choice(choice.to_owned());
    bench.run(command, &[(setting, choice)]);
}

/// A view of a box held 2 mm above the plate, sliced, with its layers shown and built.
fn layers_shown() -> (PanelBench, View3dUiMod) {
    let (mut bench, ui_mod) = view_with_commands();
    bench.harness.state_mut().gpu = Some(graphics());
    bench.import_boxes(&[[[0.0, 0.0, 2.0], [20.0, 20.0, 4.0]]]);
    bench.pick_resin();
    bench.run("slice.run", &[]);
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the slice is made", move |engine: &Engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    choose(&mut bench, "view.body", "body", "layers");
    bench.wait_until("the body is built", move |engine: &Engine| {
        engine.sliced_body(plate).is_some()
    });
    (bench, ui_mod)
}

fn body_of(bench: &PanelBench) -> Option<Arc<SlicedBody>> {
    bench.engine().sliced_body(bench.first_of(scene::PLATE))
}

#[test]
fn going_back_to_the_layers_does_not_build_them_again() {
    let (mut bench, _ui_mod) = layers_shown();
    let built = body_of(&bench).unwrap();

    choose(&mut bench, "view.body", "body", "models");
    choose(&mut bench, "view.body", "body", "layers");

    assert!(Arc::ptr_eq(&built, &body_of(&bench).unwrap()));
}

#[test]
fn plate_contact_marks_no_low_underside_on_the_sliced_layers() {
    let (mut bench, ui_mod) = layers_shown();
    let low_mm = |bench: &mut PanelBench| {
        settle(bench);
        let worn = lock(&ui_mod.shared).worn.clone().unwrap();
        match &worn.layers.expect("colours by layer").detail {
            Detail::Undersides(under) => under.low_mm,
            other => panic!("no undersides: {other:?}"),
        }
    };

    choose(&mut bench, "view.colours", "colours", "contact");
    assert_eq!(low_mm(&mut bench), 0.0);
    assert!(bench.harness.query_by_label("Low underside").is_none());

    choose(&mut bench, "view.body", "body", "models");
    assert!(low_mm(&mut bench) > 0.0);
    bench.harness.get_by_label("Low underside");
}
