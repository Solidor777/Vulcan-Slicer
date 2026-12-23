// SPDX-License-Identifier: GPL-3.0-only
//! Test fixtures: a small mod of text notes, a mod that clashes with it, and helpers that parse
//! names.

use vulcan_graph::{KindId, KindSchema, ParamSchema, ParamValues, QualifiedName};

use crate::{CommandDef, CommandId, KeyChord, MessageDef, Mod, Registrar, RegistryError};

/// The command id `text`.
pub(crate) fn cmd(text: &str) -> CommandId {
    CommandId::parse(text).unwrap()
}

/// The qualified name `text`.
pub(crate) fn qn(text: &str) -> QualifiedName {
    QualifiedName::parse(text).unwrap()
}

/// Registers one kind, `geo.note`, a command that inserts it, one that does nothing and one
/// message, in namespace `geo`.
pub(crate) struct GeoMod;

impl Mod for GeoMod {
    fn namespace(&self) -> &str {
        "geo"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.kind(KindSchema {
            id: KindId::parse("geo.note").unwrap(),
            label: "Note".into(),
            params: ParamSchema::empty(),
        })?;
        registrar.command(
            CommandDef::new(cmd("geo.add_note"), "Add note", |context, _params| {
                let note = KindId::parse("geo.note").unwrap();
                context.edit(|tx| Ok(tx.insert(&note, ParamValues::new())?))?;
                Ok(())
            })
            .with_shortcut(KeyChord::parse("Mod+Shift+N").unwrap()),
        )?;
        registrar.command(CommandDef::new(
            cmd("geo.never"),
            "Never",
            |_context, _params| Ok(()),
        ))?;
        registrar.message(MessageDef::new(qn("geo.refused"), "The note was refused."))
    }
}

/// Registers a command whose default shortcut is one of `GeoMod`'s.
pub(crate) struct ClashMod;

impl Mod for ClashMod {
    fn namespace(&self) -> &str {
        "clash"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.command(
            CommandDef::new(cmd("clash.add"), "Clash add", |_context, _params| Ok(()))
                .with_shortcut(KeyChord::parse("Mod+Shift+N").unwrap()),
        )
    }
}
