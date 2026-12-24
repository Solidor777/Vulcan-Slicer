// SPDX-License-Identifier: AGPL-3.0-only
//! The History panel: the line through the history tree that holds the current entry, with the
//! other branches folded at the entry they leave from.

use std::collections::BTreeSet;

use vulcan_cmd::Session;
use vulcan_graph::history_list::{HistoryRow, RowPlace, history_rows};
use vulcan_graph::{EntryId, Value};

use super::{ListText, command_id, glyph, row_menu, run, switch};
use crate::panel_context::follow_focus;
use crate::theme;
use crate::{PanelContext, PanelView};

/// The History panel.
#[derive(Default)]
pub(super) struct HistoryPanel {
    /// The side branches that are open, each by its first entry.
    open: BTreeSet<EntryId>,
    /// The rows of the list and what they were made from, so that they are made again only after
    /// a change: a history can hold many thousands of entries.
    rows: Option<(Made, Vec<HistoryRow>)>,
    /// The current entry the list has scrolled to.
    followed: Option<Option<EntryId>>,
}

/// What the rows were made from.
#[derive(PartialEq)]
struct Made {
    project: u64,
    revision: u64,
    current: Option<EntryId>,
    entries: usize,
    open: BTreeSet<EntryId>,
}

impl Made {
    fn now(session: &Session, open: &BTreeSet<EntryId>) -> Made {
        let history = session.editor().history();
        Made {
            project: session.project(),
            revision: session.editor().document().revision(),
            current: history.current(),
            entries: history.entries().count(),
            open: open.clone(),
        }
    }
}

impl PanelView for HistoryPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| self.list(ui, cx));
    }
}

impl HistoryPanel {
    fn list(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let session = cx.session();
        let history = session.editor().history();
        let empty = history.entries().next().is_none();
        ui.add_enabled_ui(!empty, |ui| {
            let text = cx.strings().text(ListText::ClearHistory);
            if ui.button(text).clicked() {
                cx.invoke(command_id("history.clear"));
            }
        });
        let made = Made::now(session, &self.open);
        let rows = match self.rows.take() {
            Some((before, rows)) if before == made => rows,
            _ => history_rows(history, &self.open),
        };
        let follow = (self.followed != Some(made.current)).then(|| {
            rows.iter().position(|row| {
                matches!(
                    row,
                    HistoryRow::Entry {
                        place: RowPlace::Current,
                        ..
                    }
                )
            })
        });
        self.followed = Some(made.current);
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .min_scrolled_width(0.0)
            .min_scrolled_height(0.0)
            .show_rows(ui, height, rows.len(), |ui, drawn| {
                if let Some(Some(current)) = follow {
                    let step = height + ui.spacing().item_spacing.y;
                    let below = current as f32 - drawn.start as f32;
                    let top = ui.max_rect().top() + below * step;
                    let row = egui::Rect::from_min_size(
                        egui::pos2(ui.max_rect().left(), top),
                        egui::vec2(1.0, height),
                    );
                    ui.scroll_to_rect(row, None);
                }
                let mut side = false;
                for (index, row) in rows.iter().enumerate().take(drawn.end) {
                    if let HistoryRow::SideBranch { .. } = row {
                        side = true;
                    } else if let HistoryRow::Entry { place, .. } = row {
                        side &= *place == RowPlace::Side;
                    }
                    if index >= drawn.start {
                        ui.horizontal(|ui| self.row(ui, cx, row, side));
                    }
                }
            });
        self.rows = Some((made, rows));
    }

    /// Draws one row. `side` marks a row of an open side branch or its fold row.
    fn row(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>, row: &HistoryRow, side: bool) {
        match row {
            HistoryRow::Entry {
                id, label, place, ..
            } => {
                if side {
                    ui.add_space(24.0);
                }
                let mut text = egui::RichText::new(cx.strings().message(label));
                if matches!(place, RowPlace::Future | RowPlace::Side) {
                    text = text.weak();
                }
                let current = *place == RowPlace::Current;
                let response = ui.add(egui::Button::selectable(current, text));
                follow_focus(&response);
                row_menu(&response, cx, &["edit.undo", "edit.redo", "history.clear"]);
                if response.clicked() {
                    let number = id.map_or(0, |id| i64::try_from(id.raw()).unwrap_or(i64::MAX));
                    run(cx, "history.jump", &[("entry", Value::Int(number))]);
                }
            }
            HistoryRow::SideBranch { first, count, open } => {
                let text = if *count == 1 {
                    cx.strings().text(ListText::OneSideEdit).to_owned()
                } else {
                    let count = count.to_string();
                    cx.strings()
                        .format(ListText::SideEdits, &[("count", &count)])
                };
                let icon = if *open {
                    glyph::CHEVRON_DOWN
                } else {
                    glyph::CHEVRON_RIGHT
                };
                ui.push_id(first.raw(), |ui| {
                    ui.add_space(12.0);
                    let arrow = switch(ui, icon, &text, None, true).clicked();
                    let word = egui::Label::new(egui::RichText::new(&text).weak())
                        .sense(egui::Sense::click());
                    if (ui.add(word).clicked() || arrow) && !self.open.remove(first) {
                        self.open.insert(*first);
                    }
                });
            }
        }
    }
}
