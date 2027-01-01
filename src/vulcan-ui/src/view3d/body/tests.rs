// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::Arc;

use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::Mod;

use super::super::View3dUiMod;
use super::super::view::View3dView;
use crate::fixtures::PanelBench;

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
