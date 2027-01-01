// SPDX-License-Identifier: AGPL-3.0-only
//! The Objects panel: the tree of models and groups, and the files still being read.

use std::collections::BTreeSet;
use std::time::Duration;

use vulcan_cmd::JobState;
use vulcan_graph::{Document, ObjectId, Value, scene};

use super::{
    GROUP, ListText, command_id, glyph, icon_text, is_kind, mark, refusal_at_pointer, run, select,
    shared_hint, switch, text_of, value,
};
use crate::menu::{ModelWords, model_menu};
use crate::panel_context::{follow_focus, right_clicked, scrolled_rows};
use crate::strings::define_texts;
use crate::theme;
use crate::{Icon, PanelContext, PanelView, Text};

define_texts! {
    enum ObjectsText {
        /// The entry of a row's menu that hides the selection.
        Hide => "objects.hide" = "Hide",
        /// The entry of a row's menu that deletes the selection while a drain hole is picked.
        DeleteModel => "objects.delete_model" = "Delete model",
    }
}

/// The dragged model or group.
struct Dragged(ObjectId);

/// The Objects panel.
#[derive(Default)]
pub(super) struct ObjectsPanel {
    /// The rows whose members are hidden.
    collapsed: BTreeSet<ObjectId>,
}

/// What the rows of one frame found.
#[derive(Default)]
struct Rows {
    /// The record a drag is over: a row stands for itself, the hint of an empty group for it.
    over: Option<ObjectId>,
}

impl PanelView for ObjectsPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| self.tree(ui, cx));
    }
}

impl ObjectsPanel {
    fn tree(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        scrolled_rows(ui, |ui| {
            let document = cx.session().editor().document();
            let top = scene::members(document, None);
            let reading = self.reading(ui, cx);
            if top.is_empty() && !reading {
                ui.weak(cx.strings().text(ListText::DropFiles));
                return;
            }
            let mut rows = Rows::default();
            for node in top {
                self.row(ui, cx, node, 0, &mut rows);
            }
            drop_dragged(ui, cx, rows.over);
        });
    }

    /// Draws a row with progress and Stop for each file being imported. True when any is.
    fn reading(&self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) -> bool {
        let mut any = false;
        for job in cx.jobs().iter() {
            if job.state != JobState::Running || job.command.to_string() != "file.import" {
                continue;
            }
            for (index, part) in job.parts.iter().enumerate() {
                if part.error.is_some() {
                    continue;
                }
                any = true;
                ui.horizontal(|ui| {
                    let percent = format!("{:.0}", part.progress * 100.0);
                    let args = [("name", part.name.as_str()), ("percent", &percent)];
                    ui.label(cx.strings().format(ListText::Reading, &args));
                    // One button stops the whole import.
                    if index == 0 && ui.button(cx.strings().text(ListText::Stop)).clicked() {
                        cx.cancel_job(job.id);
                    }
                });
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        any
    }

    fn row(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PanelContext<'_>,
        node: ObjectId,
        depth: usize,
        rows: &mut Rows,
    ) {
        let session = cx.session();
        let document = session.editor().document();
        let name = text_of(document, node, "name");
        let members = scene::members(document, Some(node));
        let group = is_kind(document, node, GROUP);
        let open = !self.collapsed.contains(&node);
        let visible = value(document, node, "visible") != Some(&Value::Bool(false));
        let row = ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 16.0);
            if group || !members.is_empty() {
                let (icon, key) = if open {
                    (glyph::CHEVRON_DOWN, ListText::Collapse)
                } else {
                    (glyph::CHEVRON_RIGHT, ListText::Expand)
                };
                let label = cx.strings().format(key, &[("name", name)]);
                if switch(ui, icon, &label, None, true).clicked() && !self.collapsed.remove(&node) {
                    self.collapsed.insert(node);
                }
            } else {
                ui.add_space(18.0 + ui.spacing().item_spacing.x);
            }
            swatch(ui, text_of(document, node, "colour"));
            ui.label(icon_text(if group { glyph::GROUP } else { Icon::CUBE }));
            if let Some(hint) = shared_hint(cx.strings(), document, node) {
                let colour = ui.visuals().weak_text_color();
                mark(ui, glyph::LINK, &hint, colour);
            }
            let selected = session.selection().contains(node);
            let tool = cx.tools().contains(&node);
            if tool {
                ui.weak(cx.strings().text(ListText::Tool));
            }
            // The eyes of all rows stand in one column at the right.
            let room = (ui.available_width() - 18.0 - ui.spacing().item_spacing.x).max(0.0);
            let size = egui::vec2(room, ui.spacing().interact_size.y);
            let side = egui::Layout::left_to_right(egui::Align::Center);
            let response = ui
                .allocate_ui_with_layout(size, side, |ui| {
                    ui.set_min_width(room);
                    ui.add(
                        egui::Button::selectable(selected, dimmed(name, tool))
                            .truncate()
                            .sense(egui::Sense::click_and_drag()),
                    )
                })
                .inner;
            follow_focus(&response);
            response.dnd_set_drag_payload(Dragged(node));
            if response.clicked() {
                click(ui, cx, node);
            }
            if response.double_clicked() {
                cx.invoke(command_id("object.rename"));
            }
            if response.secondary_clicked() {
                let ids = right_clicked(cx.session().selection().ids(), node);
                select(cx, ids, None);
            }
            response.context_menu(|ui| {
                let words = ModelWords {
                    hide: cx.strings().text(ObjectsText::Hide),
                    delete_model: cx.strings().text(ObjectsText::DeleteModel),
                };
                model_menu(ui, cx, visible, &words);
            });
            let (icon, key, help) = if visible {
                (glyph::EYE, ListText::Hide, ListText::HideHelp)
            } else {
                (glyph::EYE_SLASH, ListText::Show, ListText::ShowHelp)
            };
            let label = cx.strings().format(key, &[("name", name)]);
            let eye = switch(ui, icon, &label, Some(visible), true);
            if eye.on_hover_text(cx.strings().text(help)).clicked() {
                let settings = [
                    ("objects", Value::RefList(vec![node])),
                    ("visible", Value::Bool(!visible)),
                ];
                run(cx, "object.set_visible", &settings);
            }
        });
        if ui.rect_contains_pointer(row.response.rect) {
            rows.over = Some(node);
        }
        if !open {
            return;
        }
        if group && members.is_empty() {
            let hint = ui.horizontal(|ui| {
                ui.add_space((depth + 1) as f32 * 16.0);
                ui.weak(cx.strings().text(Text::DragModels));
            });
            if ui.rect_contains_pointer(hint.response.rect) {
                rows.over = Some(node);
            }
        }
        for member in members {
            self.row(ui, cx, member, depth + 1, rows);
        }
    }
}

/// The name of a row, dimmed for a tool.
fn dimmed(name: &str, tool: bool) -> egui::RichText {
    let text = egui::RichText::new(name);
    if tool { text.weak() } else { text }
}

/// A small square of the record's colour, when it has one.
fn swatch(ui: &mut egui::Ui, colour: &str) {
    if let Ok(colour) = egui::Color32::from_hex(colour) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 2.0, colour);
    }
}

/// Selects `node`: alone, added with Shift, or toggled with the command key.
fn click(ui: &egui::Ui, cx: &mut PanelContext<'_>, node: ObjectId) {
    let modifiers = ui.input(|input| input.modifiers);
    let mut ids = cx.session().selection().ids().to_vec();
    if modifiers.command && ids.contains(&node) {
        ids.retain(|&id| id != node);
    } else if modifiers.command || modifiers.shift {
        ids.retain(|&id| id != node);
        ids.push(node);
    } else {
        ids = vec![node];
    }
    select(cx, ids, None);
}

/// While a row is dragged, says why it cannot move with the record under it; on release moves it.
/// The free space of the panel stands for no parent. A selected row takes the selection along.
fn drop_dragged(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, over: Option<ObjectId>) {
    let Some(dragged) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()) else {
        return;
    };
    if !ui.rect_contains_pointer(ui.clip_rect()) {
        return;
    }
    let session = cx.session();
    let document: &Document = session.editor().document();
    let selection = session.selection();
    let moved = if selection.contains(dragged.0) {
        selection.ids().to_vec()
    } else {
        vec![dragged.0]
    };
    let parent_of = |id| match value(document, id, "parent") {
        Some(Value::Ref(parent)) => *parent,
        _ => None,
    };
    if moved.iter().all(|&id| parent_of(id) == over) || over == Some(dragged.0) {
        return;
    }
    let refused = moved
        .iter()
        .find_map(|&id| scene::check_parent(document, id, over).err());
    match refused {
        Some(why) => refusal_at_pointer(ui, &cx.strings().message(&why)),
        None if ui.input(|input| input.pointer.any_released()) => {
            let settings = [
                ("objects", Value::RefList(moved)),
                ("parent", Value::Ref(over)),
            ];
            run(cx, "object.set_parent", &settings);
        }
        None => ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing),
    }
}
