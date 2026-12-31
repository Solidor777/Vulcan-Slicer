// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::{Arc, Mutex};

use eframe::egui::Ui;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{Mod, Value};
use vulcan_graph::scene;
use vulcan_render::LayerColours;

use super::super::look::NONE;
use super::super::view::View3dView;
use super::super::{View3dUiMod, lock};
use crate::fixtures::PanelBench;
use crate::panel_context::plate_of;
use crate::preview::{Level, PreviewUiMod};
use crate::theme::{Base, stock};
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

/// The colours of the two parts of the stepped shape, 40 layers of the plate and 120 of the post,
/// and of what is above the slice.
fn parts(plate: Level, post: Level) -> Vec<[u8; 4]> {
    // The bench draws in the dark theme.
    let colour = |level: Level| stock(Base::Dark, level.role()).to_array();
    let mut colours = vec![colour(plate); 40];
    colours.resize(160, colour(post));
    colours.push(NONE);
    colours
}

#[test]
fn each_layer_wears_its_level() {
    let (mut bench, table) = stepped();
    slice(&mut bench);
    choose(&mut bench, "preview.peel_shows", "value", "area");
    choose(&mut bench, "view.colours", "colours", "peel");

    let expected = parts(Level::Top, Level::Low);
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

    // Every pull of so small a print is far below the limit of the printer.
    assert_eq!(colours(&table), parts(Level::Low, Level::Low));
    bench.harness.get_by_label("Under 7.5 N");

    choose(&mut bench, "preview.peel_shows", "value", "area");
    assert_eq!(colours(&table), parts(Level::Top, Level::Low));
    bench.harness.get_by_label("Under 100 mm\u{b2}");
    assert!(bench.harness.query_by_label("Under 7.5 N").is_none());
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
