// SPDX-License-Identifier: GPL-3.0-only
//! The command palette: a searchable list of every command, kind of step, tool, workspace and
//! recent project.
//!
//! The entries are worked out as data each frame, so their enabled state is always current. The
//! palette holds only what the user typed and which entry is chosen.

use std::cmp::Reverse;
use std::path::PathBuf;

use vulcan_cmd::{Action, CommandId};
use vulcan_graph::{ParamType, ParamValues, Value, built_in_name};

use crate::asks::addable_kinds;
use crate::editors::holds_focus;
use crate::panel_context::PanelEnv;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::{Strings, Text, labels};

define_texts! {
    pub(crate) enum PaletteText {
        /// The line shown when the query matches nothing.
        NothingFound => "palette.nothing_found" = "Nothing found",
        /// The hover text of Save.
        SaveHelp => "palette.save_help" = "Saves the project.",
        /// The hover text of Save print.
        SavePrintHelp => "palette.save_print_help" = "Saves the file for the printer.",
        /// The hover text of Duplicate.
        DuplicateHelp => "palette.duplicate_help" = "Adds a copy beside the model. Both change together.",
        /// The hover text of Fill plate.
        FillPlateHelp => "palette.fill_plate_help" = "Adds copies until the plate is full.",
        /// The hover text of Exposure test.
        ExposureTestHelp => "palette.exposure_test_help" = "Makes copies of a model with rising times, each with a tag of its time.",
        /// The name of a tool that a command also has. Placeholder: `name`.
        ToolEntry => "palette.tool_entry" = "{name} tool",
        /// The name of a kind of step that a command also has. Placeholder: `name`.
        StepEntry => "palette.step_entry" = "{name} step",
        /// The hover text of Move.
        MoveHelp => "palette.move_help" = "Moves the model by numbers you type.",
        /// The hover text of Rotate.
        TurnHelp => "palette.turn_help" = "Turns the model by the angles you type.",
        /// The hover text of Scale.
        ScaleHelp => "palette.scale_help" = "Changes the size by numbers you type.",
        /// The name of the Cut tool.
        CutModel => "palette.cut_model" = "Cut model",
        /// The hover text of Cut model.
        CutModelHelp => "palette.cut_model_help" = "Parts a model along a plane.",
    }
}

#[cfg(test)]
mod tests;

/// The source of the interface id of the palette window.
const PALETTE_ID: &str = "command_palette";

/// The width of the palette window, in logical pixels.
const PALETTE_WIDTH: f32 = 480.0;

/// The distance from the top of the window to the palette, in logical pixels.
const PALETTE_TOP: f32 = 64.0;

/// The tallest the list of entries grows before it scrolls, in logical pixels.
const LIST_HEIGHT: f32 = 320.0;

/// Score of every matched character.
const MATCH_SCORE: u32 = 1;

/// Extra score of a matched character that starts a word.
const WORD_START_BONUS: u32 = 5;

/// Extra score of a matched character that directly follows the previous matched character.
const RUN_BONUS: u32 = 3;

/// Whether `a` and `b` are the same letter, ignoring case.
fn same_letter(a: char, b: char) -> bool {
    a.to_lowercase().eq(b.to_lowercase())
}

/// How well `query` matches `label`, or `None` when it does not match.
///
/// The query's characters, spaces skipped, are matched left to right, each at its leftmost
/// position after the previous match and ignoring case. A matched character scores
/// `MATCH_SCORE`, plus `WORD_START_BONUS` when it starts a word (the first character, or one
/// after a character that is not a letter or digit), plus `RUN_BONUS` when it directly follows
/// the previous matched character. This is a greedy subsequence match: it is cheap and orders
/// word-initial and consecutive matches first, which is what a short query typed at a list of
/// short labels needs. An empty query scores 0.
pub(crate) fn fuzzy_score(query: &str, label: &str) -> Option<u32> {
    let chars: Vec<char> = label.chars().collect();
    let mut score = 0;
    let mut from = 0;
    let mut previous: Option<usize> = None;
    for wanted in query.chars().filter(|letter| *letter != ' ') {
        let at = (from..chars.len()).find(|index| same_letter(chars[*index], wanted))?;
        score += MATCH_SCORE;
        if at == 0 || !chars[at - 1].is_alphanumeric() {
            score += WORD_START_BONUS;
        }
        if previous.is_some_and(|before| before + 1 == at) {
            score += RUN_BONUS;
        }
        previous = Some(at);
        from = at + 1;
    }
    Some(score)
}

/// The indices of the `labels` that match `query`, best first.
///
/// A label equal to the query, ignoring case and surrounding spaces, comes before any other.
/// The rest follow by `fuzzy_score`, highest first. Labels of equal rank keep their input order.
pub(crate) fn rank(labels: &[&str], query: &str) -> Vec<usize> {
    let wanted = query.trim().to_lowercase();
    let mut exact = Vec::new();
    let mut scored = Vec::new();
    for (index, label) in labels.iter().enumerate() {
        if label.trim().to_lowercase() == wanted {
            exact.push(index);
        } else if let Some(score) = fuzzy_score(query, label) {
            scored.push((index, score));
        }
    }
    scored.sort_by_key(|(_, score)| Reverse(*score));
    let rest = scored.into_iter().map(|(index, _)| index);
    exact.into_iter().chain(rest).collect()
}

/// What choosing a palette entry does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PaletteAction {
    /// Invoke the command.
    Command(CommandId),
    /// Invoke the command with these settings.
    With(CommandId, ParamValues),
    /// Open the recent file at this path.
    Recent(PathBuf),
}

/// One line of the palette.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PaletteEntry {
    /// The entry's text, which the query is matched against.
    pub(crate) label: String,
    /// What the entry does, shown when the pointer rests on it and searched after the names.
    pub(crate) hover: Option<String>,
    /// The first chord that starts the entry, as the platform shows it, or why it cannot run.
    pub(crate) detail: Option<String>,
    /// Whether choosing the entry runs it.
    pub(crate) enabled: bool,
    /// What choosing the entry does.
    pub(crate) action: PaletteAction,
}

/// The entries of the palette, in order: every command that is not internal in registry order,
/// every kind of step that can be added, every tool, every workspace and every file of `recent`.
/// A recent file's detail is its full path.
pub(crate) fn entries(env: PanelEnv<'_>, recent: &[PathBuf]) -> Vec<PaletteEntry> {
    let registry = env.session().registry();
    let shortcut = |action: &Action| labels::shortcut_text(env.session(), action, env.platform);
    let commands = registry.commands().filter(|def| !def.internal);
    let commands = commands.map(|def| {
        let action = Action::Command(def.id.clone());
        let reason = env.disabled_reason(&def.id);
        PaletteEntry {
            label: labels::command_text(env.strings, registry, env.toggles, def),
            enabled: reason.is_none(),
            hover: help(&def.id).map(|key| env.strings.text(key).to_owned()),
            // A command that cannot run shows why in the place of its shortcut.
            detail: match reason {
                Some(reason) => Some(env.strings.message(&reason)),
                None => shortcut(&action),
            },
            action: PaletteAction::Command(def.id.clone()),
        }
    });
    let mut found: Vec<PaletteEntry> = commands.collect();
    let steps = told_apart(env, step_entries(env), &found, PaletteText::StepEntry);
    found.extend(steps);
    for command in ["view.tool", "view.support_tool", "workspace.show"] {
        let new = choice_entries(env, &command_id(command));
        // Both kinds of tool have a Select; one line stands for it.
        let new: Vec<PaletteEntry> = new
            .into_iter()
            .filter(|entry| !found.iter().any(|old| same_choice(old, entry)))
            .collect();
        let new = told_apart(env, new, &found, PaletteText::ToolEntry);
        found.extend(new);
    }
    let recent = recent.iter().map(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        PaletteEntry {
            label: env
                .strings
                .format(Text::PaletteRecent, &[("name", name.as_ref())]),
            detail: Some(path.display().to_string()),
            hover: None,
            enabled: true,
            action: PaletteAction::Recent(path.clone()),
        }
    });
    found.extend(recent);
    found
}

/// `new`, with each entry that reads as one of `old` named by `kind`.
fn told_apart(
    env: PanelEnv<'_>,
    mut new: Vec<PaletteEntry>,
    old: &[PaletteEntry],
    kind: PaletteText,
) -> Vec<PaletteEntry> {
    for entry in &mut new {
        if old.iter().any(|other| other.label == entry.label) {
            entry.label = env.strings.format(kind, &[("name", entry.label.as_str())]);
        }
    }
    new
}

/// One entry for each kind of step, which adds a step of that kind to the selected model.
fn step_entries(env: PanelEnv<'_>) -> Vec<PaletteEntry> {
    let session = env.session();
    let command = command_id("step.add");
    if session.registry().command(&command).is_none() {
        return Vec::new();
    }
    let reason = env
        .disabled_reason(&command)
        .map(|reason| env.strings.message(&reason));
    addable_kinds(session.editor().catalog())
        .map(|kind| {
            let value = Value::Text(kind.id.to_string());
            let params = ParamValues::from([(built_in_name("kind"), value)]);
            PaletteEntry {
                label: kind.label.clone(),
                hover: None,
                enabled: reason.is_none(),
                detail: reason.clone(),
                action: PaletteAction::With(command.clone(), params),
            }
        })
        .collect()
}

/// One entry for each choice of `command`, which runs it with that choice.
fn choice_entries(env: PanelEnv<'_>, command: &CommandId) -> Vec<PaletteEntry> {
    let session = env.session();
    let Some(def) = session.registry().command(command) else {
        return Vec::new();
    };
    let choice = def.params.defs().iter().find_map(|param| match &param.ty {
        ParamType::Choice { options } => Some((&param.name, options)),
        _ => None,
    });
    let Some((name, options)) = choice else {
        return Vec::new();
    };
    let reason = env
        .disabled_reason(command)
        .map(|reason| env.strings.message(&reason));
    options
        .iter()
        .map(|option| {
            let action = Action::Choice {
                command: command.clone(),
                option: option.id.clone(),
            };
            let cut = command.to_string() == "view.tool" && option.id == "cut";
            let text = |key| env.strings.text(key).to_owned();
            let value = Value::Choice(option.id.clone());
            let params = ParamValues::from([(name.clone(), value)]);
            PaletteEntry {
                label: if cut {
                    text(PaletteText::CutModel)
                } else {
                    option.label.clone()
                },
                hover: cut.then(|| text(PaletteText::CutModelHelp)),
                enabled: reason.is_none(),
                detail: reason
                    .clone()
                    .or_else(|| labels::shortcut_text(session, &action, env.platform)),
                action: PaletteAction::With(command.clone(), params),
            }
        })
        .collect()
}

/// Whether two entries are a tool of the same name.
fn same_choice(old: &PaletteEntry, new: &PaletteEntry) -> bool {
    let tool = |entry: &PaletteEntry| match &entry.action {
        PaletteAction::With(command, _) => command.to_string().starts_with("view."),
        _ => false,
    };
    tool(old) && tool(new) && old.label == new.label
}

/// The hover text of the command `command`, when it has one.
fn help(command: &CommandId) -> Option<PaletteText> {
    match command.to_string().as_str() {
        "file.save" => Some(PaletteText::SaveHelp),
        "slice.save" => Some(PaletteText::SavePrintHelp),
        "object.copy" => Some(PaletteText::DuplicateHelp),
        "plate.fill" => Some(PaletteText::FillPlateHelp),
        "plate.exposure_test" => Some(PaletteText::ExposureTestHelp),
        "object.move" => Some(PaletteText::MoveHelp),
        "object.turn" => Some(PaletteText::TurnHelp),
        "object.scale" => Some(PaletteText::ScaleHelp),
        _ => None,
    }
}

/// What the user decided in one frame of the palette.
#[derive(Debug, PartialEq)]
pub(crate) enum PaletteAnswer {
    /// The palette stays open.
    Open,
    /// The user closed the palette without choosing.
    Close,
    /// The user chose this entry.
    Choose(PaletteEntry),
}

/// The open palette: the query typed and the entry chosen.
pub(crate) struct Palette {
    /// What the user typed.
    query: String,
    /// The position, in the ranked list, of the chosen entry.
    choice: usize,
    /// Whether the query field still has to take the keyboard focus.
    focus_query: bool,
    /// The id of the query field, known once the field has been drawn.
    field: Option<egui::Id>,
}

impl Palette {
    /// A palette with an empty query and the first entry chosen.
    pub(crate) fn new() -> Palette {
        Palette {
            query: String::new(),
            choice: 0,
            focus_query: true,
            field: None,
        }
    }

    /// The position, in the ranked list, of the chosen entry.
    #[cfg(test)]
    pub(crate) fn choice(&self) -> usize {
        self.choice
    }

    /// The indices of the `entries` the query matches: by name, best first, then those whose
    /// hover text holds the query, ignoring case, in their input order.
    pub(crate) fn shown(&self, entries: &[PaletteEntry]) -> Vec<usize> {
        let labels: Vec<&str> = entries.iter().map(|entry| entry.label.as_str()).collect();
        let mut shown = rank(&labels, &self.query);
        let wanted = self.query.trim().to_lowercase();
        let by_hover = entries.iter().enumerate().filter(|(index, entry)| {
            let hover = entry.hover.as_ref();
            !shown.contains(index)
                && hover.is_some_and(|hover| hover.to_lowercase().contains(&wanted))
        });
        let by_hover: Vec<usize> = by_hover.map(|(index, _)| index).collect();
        shown.extend(by_hover);
        shown
    }

    /// Draws the palette over `ctx` and returns what the user decided.
    ///
    /// Up and Down move the choice, Enter chooses it and Escape closes the palette. The keys
    /// are taken from the frame's input before the query field sees them, and only while the
    /// query field has the keyboard focus. The palette closes on the first frame after the
    /// focus request in which the field has lost the focus, for example after a click outside
    /// it; a click on an entry in that frame still chooses the entry. A click on an entry
    /// chooses it. A disabled entry is drawn weak and can still be chosen, so that choosing it
    /// can say why it does nothing.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        entries: &[PaletteEntry],
        strings: &Strings,
    ) -> PaletteAnswer {
        let focused = self.focus_query
            || self
                .field
                .is_some_and(|id| ctx.memory(|memory| memory.has_focus(id)));
        let (up, down, enter, escape) = if focused {
            ctx.input_mut(|input| {
                let mut take = |key| input.consume_key(egui::Modifiers::NONE, key);
                (
                    take(egui::Key::ArrowUp),
                    take(egui::Key::ArrowDown),
                    take(egui::Key::Enter),
                    take(egui::Key::Escape),
                )
            })
        } else {
            (false, false, false, false)
        };
        if escape {
            return PaletteAnswer::Close;
        }
        let before = self.shown(entries);
        let last = before.len().saturating_sub(1);
        let mut moved = false;
        if down && self.choice < last {
            self.choice += 1;
            moved = true;
        }
        if up && self.choice > 0 {
            self.choice -= 1;
            moved = true;
        }
        if enter && let Some(index) = before.get(self.choice) {
            return PaletteAnswer::Choose(entries[*index].clone());
        }
        let mut chosen = None;
        let mut lost_focus = false;
        let name = strings.text(Text::PaletteQuery);
        egui::Window::new(PALETTE_ID)
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, PALETTE_TOP])
            .show(ctx, |ui| {
                ui.set_width(PALETTE_WIDTH);
                let field = egui::TextEdit::singleline(&mut self.query)
                    .hint_text(name)
                    .desired_width(f32::INFINITY);
                let field = ui.add(field).accessible_name(name);
                self.field = Some(field.id);
                if self.focus_query {
                    field.request_focus();
                    self.focus_query = false;
                } else {
                    lost_focus = !holds_focus(&field);
                }
                if field.changed() {
                    self.choice = 0;
                }
                let shown = self.shown(entries);
                if shown.is_empty() {
                    ui.weak(strings.text(PaletteText::NothingFound));
                }
                egui::ScrollArea::vertical()
                    .max_height(LIST_HEIGHT)
                    .show(ui, |ui| {
                        for (row, index) in shown.iter().enumerate() {
                            let entry = &entries[*index];
                            let selected = row == self.choice;
                            let mut text = egui::RichText::new(&entry.label);
                            if !entry.enabled {
                                text = text.weak();
                            }
                            let mut button = egui::Button::selectable(selected, text)
                                .min_size(egui::vec2(ui.available_width(), 0.0));
                            if let Some(detail) = &entry.detail {
                                button = button.shortcut_text(detail);
                            }
                            let mut response = ui.add(button).accessible_name(&entry.label);
                            if let Some(hover) = &entry.hover {
                                response = response.on_hover_text(hover);
                            }
                            if selected && moved {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() {
                                chosen = Some(entry.clone());
                            }
                        }
                    });
            });
        match chosen {
            Some(entry) => PaletteAnswer::Choose(entry),
            None if lost_focus => PaletteAnswer::Close,
            None => PaletteAnswer::Open,
        }
    }
}
