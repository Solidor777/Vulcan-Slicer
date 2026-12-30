// SPDX-License-Identifier: AGPL-3.0-only
//! The menu a right click opens in the picture: what can be done with the model under the
//! pointer, or with the view on empty space.

use eframe::egui::{self, Align, Layout, Pos2, Ui};
use vulcan_cmd::{ParamValues, Value};

use super::bars::View3dText;
use super::holes::picked_hole;
use super::supports::type_names;
use super::{SIDES, command_id, name};
use crate::PanelContext;

/// What a right click was on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuFor {
    Empty,
    Model,
    Support,
}

/// Draws the menu at `at` for what was clicked, and says whether it stays open.
pub(super) fn show(ui: &Ui, cx: &mut PanelContext<'_>, at: Pos2, on: MenuFor) -> bool {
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
    .show(|ui| match on {
        MenuFor::Empty => empty_entries(ui, cx),
        MenuFor::Model => model_entries(ui, cx),
        MenuFor::Support => support_entries(ui, cx),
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
    for command in ["object.group", "object.ungroup"] {
        cx.command_menu_item(ui, &command_id(command));
    }
    delete_entry(ui, cx);
    cx.command_menu_item(ui, &command_id("view.frame"));
}

/// Delete for the model under the menu. While a drain hole is picked, the Delete command takes
/// that hole, so the entry then names the model, shows no key and passes the selection.
fn delete_entry(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    if picked_hole(ui.ctx(), cx.session()).is_none() {
        cx.command_menu_item(ui, &command_id("object.delete"));
    } else if ui
        .button(cx.strings().text(View3dText::DeleteModel))
        .clicked()
    {
        let selected = cx.session().selection().ids().to_vec();
        let settings = ParamValues::from([(name("objects"), Value::RefList(selected))]);
        cx.run_command(command_id("object.delete"), settings, None);
    }
}

/// What is done with the chosen supports and fins.
fn support_entries(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    cx.command_menu_item(ui, &command_id("support.remove"));
    let types = cx.strings().text(View3dText::SupportType);
    ui.menu_button(types, |ui| {
        for known in type_names(cx, cx.session().supports().model) {
            if ui.button(&known).clicked() {
                let settings = ParamValues::from([(name("type"), Value::Text(known))]);
                cx.run_command(command_id("support.set_type"), settings, None);
            }
        }
    });
    // Braces join two supports, so a choice of fins alone has no entry for them.
    if !cx.session().supports().spots.is_empty() {
        cx.command_menu_item(ui, &command_id("support.brace"));
    }
    cx.command_menu_item(ui, &command_id("support.mirror"));
}

fn empty_entries(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    cx.command_menu_item(ui, &command_id("file.import"));
    cx.command_menu_item(ui, &command_id("view.frame_all"));
    ui.menu_button(cx.strings().text(View3dText::LookFrom), |ui| {
        for (camera, label) in SIDES {
            if ui.button(cx.strings().text(label)).clicked() {
                let side = Value::Choice(camera.id().to_owned());
                let settings = ParamValues::from([(name("side"), side)]);
                cx.run_command(command_id("view.side"), settings, None);
            }
        }
    });
}
