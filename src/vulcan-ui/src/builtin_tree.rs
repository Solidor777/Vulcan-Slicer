// SPDX-License-Identifier: GPL-3.0-only
//! The built-in menu tree: where every built-in command sits.
//!
//! One row per section, in menu order, with what it holds top to bottom. The sections of the
//! Object menu and of deleting take their built-in entries from the menu skeleton, which lists
//! commands among tools and kinds of step.

use vulcan_cmd::CommandId;

use crate::sections::*;
use crate::{MenuSection, UiRegistrar, UiRegistryError};

/// Each section and its commands.
const TREE: &[(MenuSection, &[&str])] = &[
    (FILE_DOCUMENT, &["file.new", "file.open", "file.import"]),
    (FILE_SAVE, &["file.save", "file.save_as", "file.export"]),
    (FILE_EXCHANGE, &["slice.save"]),
    (FILE_QUIT, &["app.quit"]),
    (EDIT_HISTORY, &["edit.undo", "edit.redo"]),
    (EDIT_SELECT, &["select.all", "select.none"]),
    (EDIT_MORE, &["history.clear"]),
    (EDIT_PREFERENCES, &["app.profiles", "app.settings"]),
    (STEP_ADD, &["step.add", "step.remove"]),
    (STEP_ARRANGE, &["step.up", "step.down", "step.toggle"]),
    (
        STEP_MORE,
        &[
            "step.rename",
            "step.set_colour",
            "step.freeze",
            "step.unfreeze",
            "step.toggle_shown",
            "step.replace_file",
            "slice.run",
            "graph.fold",
            "graph.unfold",
        ],
    ),
    (VIEW_WORKSPACE, &["workspace.show"]),
    (
        VIEW_MORE,
        &["graph.tidy", "layout.reset", "app.focus_next_panel"],
    ),
    (HELP_PALETTE, &["app.find"]),
];

/// Places every built-in command in its menu.
pub(crate) fn register_builtin_tree(
    registrar: &mut UiRegistrar<'_>,
) -> Result<(), UiRegistryError> {
    for (section, commands) in TREE {
        for command in *commands {
            let id = CommandId::parse(command).expect("a built-in command id is valid");
            registrar.menu_item(*section, &id)?;
        }
    }
    Ok(())
}
