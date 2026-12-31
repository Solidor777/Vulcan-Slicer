// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the right-click menu of a model.

use std::cell::Cell;
use std::rc::Rc;

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::{Mod, Registry};

use super::{MenuFor, show};
use crate::fixtures::PanelBench;
use crate::menu::MODEL_MENU;
use crate::{ListsUiMod, PanelContext, PanelView, UiRegistry, View3dUiMod};

/// The Objects panel, with the picture's menu of a model drawn over it while `view` is set.
struct Host {
    objects: Box<dyn PanelView>,
    view: Rc<Cell<bool>>,
}

impl PanelView for Host {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        self.objects.ui(ui, cx);
        if self.view.get() {
            show(ui, cx, egui::pos2(300.0, 100.0), MenuFor::Model);
        }
    }
}

/// The names of the buttons on the screen.
fn buttons(bench: &PanelBench) -> Vec<String> {
    let found = bench
        .harness
        .query_all_by(|node| node.role() == Role::Button);
    found
        .filter_map(|node| node.accesskit_node().label())
        .collect()
}

/// The names of the buttons that `open` puts on the screen.
fn opened(bench: &mut PanelBench, open: impl FnOnce(&mut PanelBench)) -> Vec<String> {
    let mut before = buttons(bench);
    open(bench);
    bench.draw();
    let mut new = buttons(bench);
    new.retain(|name| match before.iter().position(|old| old == name) {
        Some(at) => {
            before.remove(at);
            false
        }
        None => true,
    });
    new
}

#[test]
fn both_menus_of_a_model_are_the_same() {
    let lists = Registry::from_mods([&ListsUiMod as &dyn Mod]).unwrap();
    let ui = UiRegistry::build(&lists, &[&ListsUiMod]).unwrap();
    let panel = vulcan_cmd::PanelId::parse("lists.objects").unwrap();
    let view = Rc::new(Cell::new(false));
    let host = Host {
        objects: ui.panel_view(&panel).unwrap()(),
        view: Rc::clone(&view),
    };
    let mods: Vec<Box<dyn Mod>> = vec![Box::new(View3dUiMod::default())];
    let mut bench = PanelBench::with_mods(Box::new(host), mods);
    bench.import();

    let in_view = opened(&mut bench, |_| view.set(true));
    view.set(false);
    bench.draw();
    let in_list = opened(&mut bench, |bench| {
        bench.harness.get_by_label("solid").click_secondary();
    });

    assert_eq!(in_view, in_list);
    assert_eq!(in_list.len(), MODEL_MENU.len(), "{in_list:?}");
}
