// SPDX-License-Identifier: AGPL-3.0-only
//! The menu a right click opens in the picture: what can be done with the model under the
//! pointer, or with the view on empty space.

use std::sync::Mutex;

use eframe::egui::{self, Align, Layout, Pos2, Ui};
use vulcan_cmd::{ParamValues, Value};

use super::bars::View3dText;
use super::{Request, SIDES, Shared, command_id, lock, name};
use crate::PanelContext;

/// Draws the menu at `at`, for a model or for empty space, and says whether it stays open.
pub(super) fn show(
    ui: &Ui,
    cx: &mut PanelContext<'_>,
    shared: &Mutex<Shared>,
    at: Pos2,
    on_model: bool,
) -> bool {
    let mut open = true;
    egui::Popup::new(
        egui::Id::unique("view3d.menu"),
        ui.ctx().clone(),
        at,
        ui.layer_id(),
    )
    .kind(egui::PopupKind::Menu)
    .layout(Layout::top_down_justified(Align::Min))
    .style(egui::containers::menu::menu_style)
    .open_bool(&mut open)
    .show(|ui| {
        if on_model {
            model_entries(ui, cx);
        } else {
            empty_entries(ui, cx, shared);
        }
    });
    open
}

/// What the lists and menus offer for the selected model.
fn model_entries(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    cx.command_menu_item(ui, &command_id("object.rename"));
    if ui.button(cx.strings().text(View3dText::Hide)).clicked() {
        let settings = ParamValues::from([(name("visible"), Value::Bool(false))]);
        cx.run_command(command_id("object.set_visible"), settings, None);
    }
    for command in [
        "object.group",
        "object.ungroup",
        "object.delete",
        "view.frame",
    ] {
        cx.command_menu_item(ui, &command_id(command));
    }
}

fn empty_entries(ui: &mut Ui, cx: &mut PanelContext<'_>, shared: &Mutex<Shared>) {
    cx.command_menu_item(ui, &command_id("file.import_stl"));
    if ui.button(cx.strings().text(View3dText::FrameAll)).clicked() {
        lock(shared).requests.push(Request::FrameAll);
    }
    ui.menu_button(cx.strings().text(View3dText::LookFrom), |ui| {
        for (camera, label) in SIDES {
            if ui.button(label).clicked() {
                let side = Value::Choice(camera.id().to_owned());
                let settings = ParamValues::from([(name("side"), side)]);
                cx.run_command(command_id("view.side"), settings, None);
            }
        }
    });
}
