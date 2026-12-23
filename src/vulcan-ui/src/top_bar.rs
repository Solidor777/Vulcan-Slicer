// SPDX-License-Identifier: GPL-3.0-only
//! Top bars: the row of controls along the top of a panel's pane. A mod registers items through
//! `UiRegistrar`, and the dock draws them above the panel's side grid and view.
//!
//! Every item is backed by a command, so a bar adds no action outside the command registry.

use std::sync::Arc;

use vulcan_cmd::{CommandId, Session};
use vulcan_graph::{ParamValues, QualifiedName};

use crate::button_row::draw_button;
use crate::editors::{EditorEnv, FieldValue, ParamEdit, show_field};
use crate::panel_context::{PanelEnv, command_entry};
use crate::{Icon, PanelContext, labels, menu};

/// The end of a bar an item sits at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarGroup {
    /// The group that runs from the left edge of the bar.
    Start,
    /// The group that ends at the right edge of the bar.
    End,
}

/// Builds the entries of a dropdown from the session each time the dropdown is drawn.
pub type BarEntriesFn = Arc<dyn Fn(&Session) -> Vec<BarEntry> + Send + Sync>;

/// One row of a dropdown whose entries a function builds.
#[derive(Debug, Clone, PartialEq)]
pub enum BarEntry {
    /// An entry that runs `command` with exactly `params`.
    Run {
        /// The command the entry runs.
        command: CommandId,
        /// The parameters of the run.
        params: ParamValues,
        /// The text of the entry, or `None` for the command's own label.
        label: Option<String>,
    },
    /// An entry that runs `command` the way a menu entry does: it is disabled when the command
    /// is, asks for the parameters the command lacks (starting from the command's start values)
    /// and shows a failure in the status line.
    Invoke {
        /// The command the entry runs.
        command: CommandId,
        /// The text of the entry, or `None` for the command's own label.
        label: Option<String>,
    },
    /// A line between two groups of entries.
    Separator,
}

/// The entries of a dropdown.
pub enum BarEntries {
    /// A fixed list of commands, each with a choice check; the entry whose check is on is the one
    /// the dropdown's button shows.
    Fixed(Vec<vulcan_cmd::CommandId>),
    /// Entries a function builds each time the dropdown is drawn.
    Built(BarEntriesFn),
}

/// One item of a top bar.
pub enum BarItem {
    /// An icon button that runs `command` the way a menu does.
    Button {
        /// The command the button runs.
        command: CommandId,
        /// The icon the button shows.
        icon: Icon,
    },
    /// An icon button drawn pressed while the check of `command` is on.
    Toggle {
        /// The command the toggle runs; its check is a toggle.
        command: CommandId,
        /// The icon the toggle shows.
        icon: Icon,
    },
    /// A button that opens a list of entries.
    Dropdown {
        /// The name that keys the dropdown's text, `bar.<name>`.
        name: QualifiedName,
        /// The English fallback of the dropdown's text.
        label: String,
        /// What the list holds.
        entries: BarEntries,
    },
    /// A number field for the one parameter of `command`.
    Number {
        /// The command a committed value runs; it has a start function and one number parameter.
        command: CommandId,
    },
}

/// What one dropdown opens: the commands of its entries, in order, and the entries a function
/// built (empty for a fixed list).
struct Listing<'a> {
    /// The entries the dropdown's function built this frame.
    built: Vec<BarEntry>,
    /// The fixed list, when the dropdown has one.
    fixed: Option<&'a [CommandId]>,
}

impl Listing<'_> {
    /// The command of each entry that has one, in order.
    fn commands(&self) -> Vec<(&CommandId, Option<&str>)> {
        if let Some(fixed) = self.fixed {
            return fixed.iter().map(|command| (command, None)).collect();
        }
        let runs = self.built.iter().filter_map(|entry| match entry {
            BarEntry::Run { command, label, .. } | BarEntry::Invoke { command, label } => {
                Some((command, label.as_deref()))
            }
            BarEntry::Separator => None,
        });
        runs.collect()
    }
}

/// Draws the items of `start` from the left edge of `ui` and the items of `end` ending at the
/// right edge, and queues what the user did in `cx`.
///
/// The end group goes on the row of the start group, at the right edge, when its width fits beside
/// the start group. Otherwise it moves to the next row. A control that does not fit the rest of a
/// row moves whole to the next row, so no control is narrower than its content or leaves `ui`.
/// The width of every control is measured in the same frame by laying the group out on one row in
/// an invisible child ui (`measure`), so the bar does not depend on where a control landed in an
/// earlier frame. Controls are placed by these widths because a dropdown is drawn inside a child
/// ui that the wrapping layout of `ui` cannot move to the next row by itself.
pub(crate) fn show(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    start: &[BarItem],
    end: &[BarItem],
) {
    let start_widths = measure(ui, cx, start, "start_width");
    let end_widths = measure(ui, cx, end, "end_width");
    ui.horizontal_wrapped(|ui| {
        draw_group(ui, cx, start, &start_widths);
        if end.is_empty() {
            return;
        }
        let gap = ui.spacing().item_spacing.x;
        let width = end_widths.iter().sum::<f32>() + gap * (end.len() - 1) as f32;
        if ui.available_size_before_wrap().x < width + gap {
            ui.end_row();
        }
        ui.add_space((ui.available_size_before_wrap().x - width - gap).max(0.0));
        draw_group(ui, cx, end, &end_widths);
    });
}

/// Draws `items` left to right, starting a new row before a control whose width in `widths` does
/// not fit the rest of the row, unless the row holds nothing yet.
fn draw_group(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, items: &[BarItem], widths: &[f32]) {
    for (item, width) in items.iter().zip(widths) {
        let at_row_start = ui.cursor().min.x <= ui.max_rect().min.x;
        if !at_row_start && ui.available_size_before_wrap().x < *width {
            ui.end_row();
        }
        draw_item(ui, cx, item);
    }
}

/// The width in points of each of `items`, laid out together on a single row and measured now:
/// the items are drawn into an invisible child ui keyed by `salt` that is not allocated in `ui`,
/// so it takes no room and receives no input.
fn measure(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    items: &[BarItem],
    salt: &str,
) -> Vec<f32> {
    if items.is_empty() {
        return Vec::new();
    }
    let area = egui::Rect::from_min_size(
        ui.cursor().min,
        egui::vec2(f32::INFINITY, ui.spacing().interact_size.y),
    );
    let builder = egui::UiBuilder::new()
        .id_salt(salt)
        .max_rect(area)
        .layout(egui::Layout::left_to_right(egui::Align::Center))
        .sizing_pass()
        .invisible();
    let mut probe = ui.new_child(builder);
    let gap = ui.spacing().item_spacing.x;
    let mut right = area.min.x;
    let mut widths = Vec::with_capacity(items.len());
    for (n, item) in items.iter().enumerate() {
        draw_item(&mut probe, cx, item);
        let next = probe.min_rect().max.x;
        let spacing = if n == 0 { 0.0 } else { gap };
        widths.push(next - right - spacing);
        right = next;
    }
    widths
}

/// Draws one item.
fn draw_item(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, item: &BarItem) {
    match item {
        BarItem::Button { command, icon } | BarItem::Toggle { command, icon } => {
            icon_button(ui, cx, command, *icon);
        }
        BarItem::Dropdown { label, entries, .. } => dropdown(ui, cx, label, entries),
        BarItem::Number { command } => number_field(ui, cx, command),
    }
}

/// Draws the icon button of `command`; it is pressed while the command's check is on, and a click
/// invokes the command.
fn icon_button(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, command: &CommandId, icon: Icon) {
    let side = ui.spacing().interact_size.y;
    let Some((response, _)) = draw_button(ui, cx.env(), (command, icon), side, false) else {
        return;
    };
    if response.clicked() {
        cx.invoke(command.clone());
    }
}

/// What a click in a dropdown's list asked for.
enum Picked {
    /// Run the command the way a menu does.
    Invoke(CommandId),
    /// Run the command with exactly these parameters.
    Run(CommandId, ParamValues),
}

/// The text of the first entry of `listing` whose command's check is on.
fn checked_text(env: PanelEnv<'_>, listing: &Listing<'_>) -> Option<String> {
    let session = env.session();
    let checked = |command: &CommandId| matches!(session.check_state(command), Some((_, true)));
    let (command, label) = listing
        .commands()
        .into_iter()
        .find(|(command, _)| checked(command))?;
    let registry = session.registry();
    Some(label.map_or_else(
        || labels::command_name(env.strings, registry, env.toggles, command),
        str::to_owned,
    ))
}

/// Draws the entry of the fixed list or of the built list in the open list of a dropdown and
/// returns what a click on it asked for.
fn list_entries(ui: &mut egui::Ui, env: PanelEnv<'_>, listing: &Listing<'_>) -> Option<Picked> {
    let mut picked = None;
    if let Some(fixed) = listing.fixed {
        for command in fixed {
            if command_entry(ui, env, command) {
                picked = Some(Picked::Invoke(command.clone()));
            }
        }
        return picked;
    }
    let registry = env.session().registry();
    for entry in &listing.built {
        let (command, label, params) = match entry {
            BarEntry::Run {
                command,
                params,
                label,
            } => (command, label, Some(params)),
            BarEntry::Invoke { command, label } => (command, label, None),
            BarEntry::Separator => {
                ui.separator();
                continue;
            }
        };
        let text = label
            .clone()
            .unwrap_or_else(|| labels::command_name(env.strings, registry, env.toggles, command));
        let enabled = env.session().is_enabled(command);
        let look = menu::EntryLook {
            text: &text,
            shortcut: None,
            enabled,
            check: env.session().check_state(command),
            reason: None,
            gutter: false,
            icon: None,
        };
        if menu::entry(ui, &look) && enabled {
            picked = Some(match params {
                Some(params) => Picked::Run(command.clone(), params.clone()),
                None => Picked::Invoke(command.clone()),
            });
        }
    }
    picked
}

/// Draws the dropdown `name` (key and English fallback) of `entries`. The button shows the text of
/// the first checked entry, or the dropdown's own text, and is named by the dropdown's own text.
fn dropdown(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, label: &str, entries: &BarEntries) {
    let env = cx.env();
    let listing = match entries {
        BarEntries::Fixed(commands) => Listing {
            built: Vec::new(),
            fixed: Some(commands),
        },
        BarEntries::Built(build) => Listing {
            built: build(env.session()),
            fixed: None,
        },
    };
    let own = label.to_owned();
    let shown = checked_text(env, &listing).unwrap_or_else(|| own.clone());
    let enabled = listing
        .commands()
        .iter()
        .any(|(command, _)| env.session().is_enabled(command));
    let mut picked = None;
    let opened = ui
        .add_enabled_ui(enabled, |ui| {
            ui.menu_button(shown.as_str(), |ui| {
                picked = list_entries(ui, env, &listing);
                if picked.is_some() {
                    ui.close();
                }
            })
        })
        .inner;
    let id = opened.response.id;
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_label(own);
        node.set_value(shown);
    });
    match picked {
        Some(Picked::Invoke(command)) => cx.invoke(command),
        Some(Picked::Run(command, params)) => cx.run_command(command, params, None),
        None => {}
    }
}

/// Draws the number field of the one parameter of `command`, and runs the command when the user
/// commits a value.
fn number_field(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, command: &CommandId) {
    let env = cx.env();
    let registry = env.session().registry();
    let Some(def) = registry.command(command) else {
        return;
    };
    let (Some(start), [param]) = (def.start, def.params.defs()) else {
        return;
    };
    let values = start(env.session(), cx.interface());
    let shown = match values.get(&param.name).or(param.default.as_ref()) {
        Some(value) => FieldValue::Single(value.clone()),
        None => FieldValue::Missing,
    };
    let name = labels::command_text(env.strings, registry, env.toggles, def);
    let editor = EditorEnv {
        strings: env.strings,
        enabled: env.session().is_enabled(command),
    };
    let (change, response) = show_field(ui, param, &shown, &editor);
    response.accessible_name(&name);
    if let Some(change) = change
        && let ParamEdit::Set(value) = change.edit
    {
        let params = ParamValues::from([(param.name.clone(), value)]);
        cx.run_command(command.clone(), params, change.gesture);
    }
}
