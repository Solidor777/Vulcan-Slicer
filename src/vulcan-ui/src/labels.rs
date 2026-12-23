// SPDX-License-Identifier: GPL-3.0-only
//! The text the shell shows for a command and its shortcut.
//!
//! Menus, the toolbar, the palette and the status line all take a command's text from here, so
//! a command reads the same wherever it appears.

use std::collections::BTreeMap;

use vulcan_cmd::{Action, CommandDef, CommandId, PanelId, Platform, Registry, Session};
use vulcan_graph::ParamType;

use crate::{Strings, Text};

#[cfg(test)]
mod tests;

/// The name of the command `def`.
///
/// A command that `toggles` pairs with a panel shows or hides that panel, and is named after
/// the panel. Any other command has its own label.
pub(crate) fn command_text(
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
        Some(def) => command_text(strings, registry, toggles, def),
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
