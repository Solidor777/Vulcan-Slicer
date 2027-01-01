// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::{Arc, Mutex};

use eframe::egui::Ui;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{Mod, Value};
use vulcan_graph::scene;
use vulcan_render::{Detail, LayerColours};

use super::super::look::NONE;
use super::super::view::View3dView;
use super::super::{View3dUiMod, lock};
use super::rating;
use crate::fixtures::PanelBench;
use crate::panel_context::plate_of;
use crate::preview::{Level, PreviewUiMod};
use crate::strings::TextKey;
use crate::theme::{Base, Role, stock};
use crate::{PanelContext, PanelView};

type Table = Arc<Mutex<Option<Arc<LayerColours>>>>;

/// The view, which also keeps the colours by layer of the frame.
struct Probe {
    view: View3dView,
    ui_mod: View3dUiMod,
    table: Table,
}

impl PanelView for Probe {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let plate = plate_of(cx.session());
        let shared = &self.ui_mod.shared;
        *lock(&self.table) = super::look::layer_colours(&lock(shared), ui.ctx(), cx, plate);
        self.view.ui(ui, cx);
    }
}

/// The view over a plate 20 mm each way and 2 mm high with a post 5 mm each way on it, up to
/// 8 mm, with a resin chosen.
fn stepped() -> (PanelBench, Table) {
    let ui_mod = View3dUiMod::default();
    let table = Table::default();
    let probe = Probe {
        view: View3dView::new(Arc::clone(&ui_mod.shared)),
        ui_mod: ui_mod.clone(),
        table: Arc::clone(&table),
    };
    let mods: Vec<Box<dyn Mod>> = vec![Box::new(PreviewUiMod), Box::new(ui_mod)];
    let mut bench = PanelBench::with_mods(Box::new(probe), mods);
    bench.import_boxes(&[
        [[0.0, 0.0, 0.0], [20.0, 20.0, 2.0]],
        [[5.0, 5.0, 2.0], [10.0, 10.0, 8.0]],
    ]);
    bench.pick_resin();
    (bench, table)
}

fn slice(bench: &mut PanelBench) {
    bench.run("slice.run", &[]);
    let plate = plate_of(bench.engine().session());
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
}

fn choose(bench: &mut PanelBench, command: &str, setting: &str, id: &str) {
    bench.run(command, &[(setting, Value::Choice(id.to_owned()))]);
}

/// The colours by layer of the last frame.
fn colours(table: &Table) -> Vec<[u8; 4]> {
    lock(table)
        .clone()
        .expect("peel has colours")
        .colours
        .clone()
}

/// The colour of `level` in the dark theme, which the bench draws in.
fn colour(level: Level) -> [u8; 4] {
    stock(Base::Dark, level.role()).to_array()
}

/// The colour a quarter of the way from the lowest level to the next: that of the post, whose area
/// is a sixteenth of the plate's.
fn post_colour() -> [u8; 4] {
    let (low, middle) = (colour(Level::Low), colour(Level::Middle));
    [0, 1, 2, 3].map(|c| (f32::from(low[c]) * 0.75 + f32::from(middle[c]) * 0.25).round() as u8)
}

/// The colours of the two parts of the stepped shape, 40 layers of the plate and 120 of the post,
/// and of what is above the slice.
fn stacked(plate: [u8; 4], post: [u8; 4]) -> Vec<[u8; 4]> {
    let mut colours = vec![plate; 40];
    colours.resize(160, post);
    colours.push(NONE);
    colours
}

#[test]
fn each_layer_wears_the_blend_of_its_share() {
    let (mut bench, table) = stepped();
    slice(&mut bench);
    choose(&mut bench, "preview.peel_shows", "value", "area");
    choose(&mut bench, "view.colours", "colours", "peel");

    let expected = stacked(colour(Level::Top), post_colour());
    assert_eq!(colours(&table), expected);
    assert_eq!(lock(&table).as_ref().unwrap().layer_mm, 0.05);
    assert!(bench.harness.query_by_label("Old").is_none());

    // A slice out of date keeps its colours.
    let step = Value::Ref(Some(bench.first_of(scene::SLICE)));
    let height = [
        ("step", step),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &height);
    bench.draw();
    assert_eq!(colours(&table), expected);
    assert_eq!(lock(&table).as_ref().unwrap().layer_mm, 0.05);
    bench.harness.get_by_label("Old");
}

#[test]
fn the_colours_change_with_the_value_chosen() {
    let (mut bench, table) = stepped();
    slice(&mut bench);
    choose(&mut bench, "view.colours", "colours", "peel");

    // The pull colours each part, so no layer has a colour of its own.
    assert_eq!(colours(&table), stacked(NONE, NONE));
    assert!(matches!(
        lock(&table).as_ref().unwrap().detail,
        Detail::Parts(_)
    ));
    bench.harness.get_by_label_contains("Under ");

    choose(&mut bench, "preview.peel_shows", "value", "area");
    assert_eq!(colours(&table), stacked(colour(Level::Top), post_colour()));
    bench.harness.get_by_label("Under 100 mm\u{b2}");
}

#[test]
fn the_strongest_part_of_a_print_stands_out() {
    let (mut bench, table) = stepped();
    slice(&mut bench);
    choose(&mut bench, "view.colours", "colours", "peel");

    let plate = plate_of(bench.engine().session());
    let volume = bench.engine().slice(plate).volume.expect("a pull volume");
    // The printer states 30 N, far more than any part of this shape is pulled with.
    assert!(volume.largest_n() < 30.0, "{}", volume.largest_n());
    let held = lock(&table).clone().expect("peel has colours");
    let Detail::Parts(parts) = &held.detail else {
        panic!("no parts: {held:?}");
    };
    assert_eq!(parts.whole, volume.largest_n() / volume.unit_n);
    bench.harness.get_by_label_contains(" N of 30 N");
}

#[test]
fn without_a_slice_peel_is_grey_and_says_why() {
    let (mut bench, table) = stepped();
    choose(&mut bench, "view.colours", "colours", "peel");
    assert!(lock(&table).is_none());

    bench.harness.get_by_label("Colours").click();
    bench.draw();
    let entry = bench.harness.get_by_label("Peel");
    assert!(entry.accesskit_node().is_disabled());
    entry.hover();
    bench.draw();
    bench.harness.get_by_label("Slice first.");
}

#[test]
fn plate_contact_says_how_well_the_print_is_held() {
    let (mut bench, table) = stepped();
    choose(&mut bench, "view.colours", "colours", "contact");
    bench.draw();
    bench.harness.get_by_label("Slice for area");

    slice(&mut bench);
    bench.draw();
    let held = lock(&table).clone().expect("contact has colours");
    let Detail::Undersides(under) = held.detail else {
        panic!("no undersides: {held:?}");
    };
    let green = stock(Base::Dark, Role::Contact).to_array();
    assert_eq!(under.on_plate, [green[0], green[1], green[2]]);
    for words in [
        "On the plate",
        "Low underside",
        "Contact: 400 mm\u{b2}",
        "100 % of largest layer",
        "Excellent",
    ] {
        bench.harness.get_by_label(words);
    }
    assert!(bench.harness.query_by_label("Old").is_none());

    // The area is that of the slice, which an edit leaves behind.
    let step = Value::Ref(Some(bench.first_of(scene::SLICE)));
    let height = [
        ("step", step),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &height);
    bench.draw();
    bench.harness.get_by_label("Old");
}

#[test]
fn a_weakly_held_model_is_named_beside_one_that_holds() {
    let (mut bench, _) = stepped();
    // A table on a post 5 mm each way, beside the models of the bench.
    bench.import_boxes(&[
        [[40.0, 0.0, 0.0], [45.0, 5.0, 2.0]],
        [[32.0, -8.0, 2.0], [52.0, 12.0, 4.0]],
    ]);
    choose(&mut bench, "view.colours", "colours", "contact");
    slice(&mut bench);
    bench.draw();
    // 25 mm2 of the 400 mm2 of the table top.
    for words in [
        "Contact: 25 mm\u{b2}",
        "6 % of largest layer",
        "boxes: Weak",
    ] {
        bench.harness.get_by_label(words);
    }
}

#[test]
fn the_contact_is_rated_by_its_share_of_the_largest_layer() {
    for (contact_mm2, word) in [
        (0.0, "view3d.no_contact"),
        (4.0, "view3d.poor"),
        (5.0, "view3d.weak"),
        (15.0, "view3d.good"),
        (30.0, "view3d.excellent"),
    ] {
        assert_eq!(rating(contact_mm2, 100.0).1.key(), word, "{contact_mm2}");
    }
}
