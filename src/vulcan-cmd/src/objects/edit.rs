// SPDX-License-Identifier: AGPL-3.0-only
//! Undo, redo, jumps through the history and clearing it.

use vulcan_graph::{EntryId, ParamType, ParamValues, Value};

use super::{command_id, name, schema, setting};
use crate::{CommandDef, KeyChord, Mod, Registrar, RegistryError};

/// Undo and redo.
#[derive(Debug, Clone, Copy, Default)]
pub struct EditMod;

impl Mod for EditMod {
    fn namespace(&self) -> &str {
        "edit"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let chord = |text| KeyChord::parse(text).expect("a built-in shortcut is valid");
        registrar.command(
            CommandDef::new(command_id("edit.undo"), "Undo", |context, _params| {
                context.editor_mut().undo()?;
                Ok(())
            })
            .with_shortcut(chord("Mod+Z"))
            .with_enabled(|session, _| session.editor().can_undo()),
        )?;
        registrar.command(
            CommandDef::new(command_id("edit.redo"), "Redo", |context, _params| {
                context.editor_mut().redo()?;
                Ok(())
            })
            .with_shortcut(chord("Mod+Y"))
            .with_enabled(|session, _| session.editor().can_redo()),
        )
    }
}

/// Jumping to a history entry and clearing the history.
#[derive(Debug, Clone, Copy, Default)]
pub struct HistoryMod;

impl Mod for HistoryMod {
    fn namespace(&self) -> &str {
        "history"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let entry = setting(
            "entry",
            "Entry",
            ParamType::Int {
                min: 0,
                max: i64::MAX,
            },
            None,
            "The number of the history entry; 0 is the start.",
        );
        registrar.command(
            CommandDef::new(
                command_id("history.jump"),
                "Jump in history",
                |context, params: &ParamValues| {
                    let number = match params.get(&name("entry")) {
                        Some(Value::Int(number)) => number.unsigned_abs(),
                        _ => 0,
                    };
                    context.editor_mut().jump(EntryId::from_raw(number))?;
                    Ok(())
                },
            )
            .with_params(schema(vec![entry]))
            .internal(),
        )?;
        registrar.command(CommandDef::new(
            command_id("history.clear"),
            "Clear history",
            |context, _params| {
                context.editor_mut().clear_history();
                Ok(())
            },
        ))
    }
}
