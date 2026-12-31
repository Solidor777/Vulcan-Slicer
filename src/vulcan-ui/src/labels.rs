// SPDX-License-Identifier: GPL-3.0-only
//! The text the shell shows for a command and its shortcut.
//!
//! Menus, the toolbar, the palette and the status line all take a command's text from here, so
//! a command reads the same wherever it appears.

use std::collections::BTreeMap;

use egui::emath::round_to_decimals;
use vulcan_cmd::{Action, CommandDef, CommandId, PanelId, Platform, Registry, Session};
use vulcan_graph::{Object, ParamType, Unit, Value, built_in_name};

use crate::asks::opens_question;
use crate::units::{DECIMALS, to_display};
use crate::{Strings, Text};

#[cfg(test)]
mod tests;

/// The fact line of the Place step `step`: each move, turn and scale that differs from none, in
/// millimetres, degrees and percent.
pub(crate) fn placement_text(strings: &Strings, step: &Object) -> String {
    let value = |name: &str| step.value(&built_in_name(name));
    let shown = |unit, number| round_to_decimals(to_display(unit, number), DECIMALS) + 0.0;
    let mut parts = Vec::new();
    for (name, unit, text) in [
        ("move", Unit::Millimetre, Text::PlaceMove),
        ("turn", Unit::Radian, Text::PlaceTurn),
    ] {
        let Some(Value::Point3(vector) | Value::Rotation(vector)) = value(name) else {
            continue;
        };
        let axes: Vec<String> = ["X", "Y", "Z"]
            .into_iter()
            .zip(vector.to_array())
            .map(|(axis, number)| (axis, shown(unit, number)))
            .filter(|(_, number)| *number != 0.0)
            .map(|(axis, number)| format!("{axis} {number}"))
            .collect();
        if !axes.is_empty() {
            parts.push(strings.format(text, &[("axes", &axes.join(" "))]));
        }
    }
    let factors = ["scale_x", "scale_y", "scale_z"].map(|name| match value(name) {
        Some(Value::Number { value, .. }) => shown(Unit::Dimensionless, *value),
        _ => 100.0,
    });
    if factors != [100.0; 3] {
        let [x, y, z] = factors;
        let factors = if x == y && y == z {
            format!("{x} %")
        } else {
            format!("X {x} Y {y} Z {z} %")
        };
        parts.push(strings.format(Text::PlaceScale, &[("factors", &factors)]));
    }
    if parts.is_empty() {
        return strings.text(Text::PlaceNone).to_owned();
    }
    parts.join(", ")
}

/// The name of the command `def` as an entry that runs it shows it: `plain_text`, with "…" when
/// the command opens a question.
pub(crate) fn command_text(
    strings: &Strings,
    registry: &Registry,
    toggles: &BTreeMap<CommandId, PanelId>,
    def: &CommandDef,
) -> String {
    let mut text = plain_text(strings, registry, toggles, def);
    if opens_question(&def.id) {
        text.push('…');
    }
    text
}

/// The name of the command `def`.
///
/// A command that `toggles` pairs with a panel shows or hides that panel, and is named after
/// the panel. Any other command has its own label.
fn plain_text(
    strings: &Strings,
    registry: &Registry,
    toggles: &BTreeMap<CommandId, PanelId>,
    def: &CommandDef,
) -> String {
    let Some(panel) = toggles.get(&def.id) else {
        return def.label.clone();
    };
    let name = match registry.panel(panel) {
        Some(panel) => panel.label.clone(),
        None => panel.to_string(),
    };
    strings.format(Text::LabelTogglePanel, &[("panel", &name)])
}

/// The name of the command `command` as menus show it, or the id's text for a command no mod
/// registered.
pub(crate) fn command_name(
    strings: &Strings,
    registry: &Registry,
    toggles: &BTreeMap<CommandId, PanelId>,
    command: &CommandId,
) -> String {
    match registry.command(command) {
        Some(def) => plain_text(strings, registry, toggles, def),
        None => command.to_string(),
    }
}

/// The name of `action`: that of its command, or the label of the option it chooses.
pub(crate) fn action_text(
    strings: &Strings,
    registry: &Registry,
    toggles: &BTreeMap<CommandId, PanelId>,
    action: &Action,
) -> String {
    match action {
        Action::Command(command) => command_name(strings, registry, toggles, command),
        Action::Choice { command, option } => {
            let defs = registry.command(command).map(|def| def.params.defs());
            let chosen = defs.into_iter().flatten().find_map(|def| match &def.ty {
                ParamType::Choice { options } => options.iter().find(|known| known.id == *option),
                _ => None,
            });
            chosen.map_or_else(|| option.clone(), |known| known.label.clone())
        }
    }
}

/// The first chord that starts `action`, as `platform` shows it, or `None` when no chord does.
pub(crate) fn shortcut_text(
    session: &Session,
    action: &Action,
    platform: Platform,
) -> Option<String> {
    let chords = session.keymap().chords_for(action);
    chords.first().map(|chord| chord.label(platform))
}
