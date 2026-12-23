// SPDX-License-Identifier: AGPL-3.0-only
//! The History panel: the path through the history tree that holds the current entry, with the
//! other branches folded at the entry they leave from.

use std::collections::{BTreeMap, BTreeSet};

use vulcan_graph::{EntryId, History, Value};

use super::{ListText, glyph, run, switch};
use crate::panel_context::{follow_focus, scrolled_rows};
use crate::theme;
use crate::{PanelContext, PanelView};

/// The History panel.
#[derive(Default)]
pub(super) struct HistoryPanel {
    /// The side branches that are open, each by its first entry.
    open: BTreeSet<EntryId>,
    /// The bytes clearing would free, while the question is asked.
    asking: Option<u64>,
}

/// The entries below each entry, oldest first.
type Children = BTreeMap<Option<EntryId>, Vec<EntryId>>;

impl PanelView for HistoryPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| self.list(ui, cx));
    }
}

impl HistoryPanel {
    fn list(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let history = cx.session().editor().history();
        let empty = history.entries().next().is_none();
        ui.add_enabled_ui(!empty, |ui| {
            let text = cx.strings().text(ListText::ClearHistory);
            if ui.button(text).clicked() {
                self.asking = Some(cx.clearable_bytes());
            }
        });
        self.ask(ui, cx);
        scrolled_rows(ui, |ui| {
            let mut children = Children::new();
            for entry in history.entries() {
                children.entry(entry.parent()).or_default().push(entry.id());
            }
            let path = path(history, &children);
            let current = history.current();
            let mut ahead = false;
            for &at in &path {
                entry_row(ui, cx, history, at, ahead);
                ahead |= at == current;
                let sides = children.get(&at).into_iter().flatten();
                for &side in sides.filter(|&&side| !path.contains(&Some(side))) {
                    self.branch(ui, cx, history, &children, side);
                }
            }
        });
    }

    /// Draws the fold of the branch that starts at `first`, and its entries when it is open.
    fn branch(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PanelContext<'_>,
        history: &History,
        children: &Children,
        first: EntryId,
    ) {
        let mut entries = vec![first];
        let mut next = 0;
        while let Some(&id) = entries.get(next) {
            entries.extend(children.get(&Some(id)).into_iter().flatten());
            next += 1;
        }
        entries.sort_unstable_by_key(|id| id.raw());
        let text = if entries.len() == 1 {
            cx.strings().text(ListText::OneSideEdit).to_owned()
        } else {
            let count = entries.len().to_string();
            cx.strings()
                .format(ListText::SideEdits, &[("count", &count)])
        };
        let open = self.open.contains(&first);
        let icon = if open {
            glyph::CHEVRON_DOWN
        } else {
            glyph::CHEVRON_RIGHT
        };
        ui.push_id(first.raw(), |ui| {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let arrow = switch(ui, icon, &text, None, true).clicked();
                let word =
                    egui::Label::new(egui::RichText::new(&text).weak()).sense(egui::Sense::click());
                if (ui.add(word).clicked() || arrow) && !self.open.remove(&first) {
                    self.open.insert(first);
                }
            });
            if self.open.contains(&first) {
                for id in entries {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        entry_row(ui, cx, history, Some(id), true);
                    });
                }
            }
        });
    }

    /// The question before clearing, while it is asked.
    fn ask(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let Some(bytes) = self.asking else {
            return;
        };
        let title = cx.strings().text(ListText::ClearHistory);
        let size = size_text(bytes);
        let question = cx.strings().format(ListText::ClearAsk, &[("size", &size)]);
        let modal = egui::Modal::new(ui.scope_id().with("clear")).show(ui.ctx(), |ui| {
            ui.set_max_width(320.0);
            ui.heading(title);
            ui.label(question);
            ui.horizontal(|ui| {
                if ui.button(title).clicked() {
                    run(cx, "history.clear", &[]);
                    ui.close();
                }
                if ui.button(cx.strings().text(ListText::Cancel)).clicked() {
                    ui.close();
                }
            });
        });
        if modal.should_close() {
            self.asking = None;
        }
    }
}

/// The start, the entries down to the current one, and those redo would go through: the entry
/// used last below the current one, then the newest below each.
fn path(history: &History, children: &Children) -> Vec<Option<EntryId>> {
    let parent = |id: &EntryId| history.entry(*id).and_then(|entry| entry.parent());
    let mut path: Vec<Option<EntryId>> = std::iter::successors(history.current(), parent)
        .map(Some)
        .collect();
    path.push(None);
    path.reverse();
    let newest = |id: &EntryId| children.get(&Some(*id))?.last().copied();
    path.extend(std::iter::successors(history.next(), newest).map(Some));
    path
}

/// One entry, or the start, as a row that jumps to it. `aside` greys an entry that is not part
/// of the present state.
fn entry_row(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    history: &History,
    at: Option<EntryId>,
    aside: bool,
) {
    let text = at.and_then(|id| history.entry(id)).map_or_else(
        || cx.strings().text(ListText::Start).to_owned(),
        |entry| cx.strings().message(entry.label()),
    );
    let mut text = egui::RichText::new(text);
    if aside {
        text = text.weak();
    }
    let response = ui.add(egui::Button::selectable(history.current() == at, text));
    follow_focus(&response);
    if response.clicked() {
        let number = at.map_or(0, |id| i64::try_from(id.raw()).unwrap_or(i64::MAX));
        run(cx, "history.jump", &[("entry", Value::Int(number))]);
    }
}

/// A number of bytes in the largest decimal unit that keeps it at one or more.
fn size_text(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes >= 1e9 {
        format!("{:.1} GB", bytes / 1e9)
    } else if bytes >= 1e6 {
        format!("{:.1} MB", bytes / 1e6)
    } else {
        format!("{:.0} KB", bytes / 1e3)
    }
}
