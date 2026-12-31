// SPDX-License-Identifier: AGPL-3.0-only

use vulcan_cmd::Mod;
use vulcan_cmd::slice::SliceState;

use egui_kittest::kittest::Queryable;

use super::super::PreviewUiMod;
use super::*;
use crate::fixtures::PanelBench;

fn flat(area_mm2: f64, pull_n: f64) -> LayerFigure {
    LayerFigure {
        area_mm2,
        middle_mm: Some([0.0, 0.0]),
        pull_n,
    }
}

/// The Peel panel over a box 10 mm each way, with a resin chosen.
fn boxed() -> PanelBench {
    let mods: Vec<Box<dyn Mod>> = vec![
        Box::new(PreviewUiMod),
        Box::new(crate::View3dUiMod::default()),
    ];
    let mut bench = PanelBench::with_mods(Box::<PeelPanel>::default(), mods);
    bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]]]);
    bench.pick_resin();
    bench
}

fn wait_for_slice(bench: &mut PanelBench) {
    let plate = plate_of(bench.engine().session());
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
}

#[test]
fn a_peak_survives_when_layers_outnumber_points() {
    let mut pulls = vec![1.0; 5000];
    pulls[3217] = 30.0;
    let points = points(&pulls, 200);
    assert_eq!(points.len(), 200);
    let highest = points.iter().map(|point| point.high).fold(0.0, f64::max);
    assert_eq!(highest, 30.0);
}

#[test]
fn a_pull_is_red_only_near_the_limit_of_the_printer() {
    let figures = [flat(100.0, 8.0), flat(100.0, 28.0)];
    let changes = changes(&figures);
    let of = |limit| levels(PeelValue::Pull, &figures, &changes, limit);
    assert_eq!(of(Some(30.0)), [Level::Middle, Level::Top]);
    assert_eq!(of(Some(200.0)), [Level::Low, Level::Low]);
    assert_eq!(of(None), [Level::Middle, Level::Top]);
}

#[test]
fn a_click_goes_to_the_layer() {
    let mut bench = boxed();
    bench.run("slice.run", &[]);
    wait_for_slice(&mut bench);
    let plate = plate_of(bench.engine().session());
    let count = bench.engine().slice(plate).figures.len();
    let area = bench.harness.get_by_label("Peel graph").rect();
    let left = area.left() + LEFT;
    let width = area.right() - 4.0 - left;
    let wanted = count * 3 / 4;
    let x = left + width * (wanted as f32 + 0.5) / count as f32;
    let at = egui::pos2(x, area.center().y);
    bench.harness.hover_at(at);
    bench.harness.drag_at(at);
    bench.harness.drop_at(at);
    bench.draw();
    let shown = bench.engine().session().view_state().layer;
    assert_eq!(shown as usize, wanted);
}

#[test]
fn a_fast_lift_on_a_large_layer_is_marked() {
    let lift = Lift {
        speed_mm_s: 2.0,
        height_mm: 6.0,
    };
    let figures = [flat(10.0, 0.0), flat(100.0, 0.0)];
    let [fast, short] = bands(&figures, 0, lift, lift);
    assert_eq!(fast, std::iter::once(1..2).collect::<Vec<_>>());
    assert!(short.is_empty());
}

#[test]
fn without_a_slice_the_panel_offers_to_slice() {
    let mut bench = boxed();
    assert!(
        bench
            .harness
            .query_by_label("Slice to see the pull.")
            .is_some()
    );
    bench.harness.get_by_label("Slice").click();
    bench.draw();
    wait_for_slice(&mut bench);
    assert!(bench.harness.query_by_label("Peel graph").is_some());
}
