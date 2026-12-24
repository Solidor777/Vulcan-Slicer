// SPDX-License-Identifier: GPL-3.0-only
//! Tests for building a registry from mods: order, lookups, namespaces, duplicates and messages.

use vulcan_graph::{KindId, KindSchema, Namespace, ParamDef, ParamName, ParamSchema, ParamType};

use super::*;
use crate::fixtures::{GeoMod, cmd, qn};

/// A command that does nothing, with the id `id`.
fn idle(id: &str) -> CommandDef {
    CommandDef::new(cmd(id), "Idle", |_context, _params| Ok(()))
}

/// Registers the same command twice.
struct TwiceMod;

impl Mod for TwiceMod {
    fn namespace(&self) -> &str {
        "twice"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.command(idle("twice.a"))?;
        registrar.command(idle("twice.a"))
    }
}

/// Registers a command in another mod's namespace.
struct TrespassMod;

impl Mod for TrespassMod {
    fn namespace(&self) -> &str {
        "mine"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.command(idle("theirs.a"))
    }
}

/// Gives a namespace that is not a valid one.
struct BadNameMod;

impl Mod for BadNameMod {
    fn namespace(&self) -> &str {
        "Bad-Name"
    }

    fn register(&self, _registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        Ok(())
    }
}

/// Registers a message in another mod's namespace.
struct ForeignMessageMod;

impl Mod for ForeignMessageMod {
    fn namespace(&self) -> &str {
        "fm"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.message(MessageDef::new(qn("other.hello"), "Hello."))
    }
}

/// Registers a command, then a message with the command's id as its key.
struct CommandThenMessageMod;

impl Mod for CommandThenMessageMod {
    fn namespace(&self) -> &str {
        "ctm"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.command(idle("ctm.go"))?;
        registrar.message(MessageDef::new(qn("ctm.go"), "Go."))
    }
}

/// Registers a message, then a command whose id is the message's key.
struct MessageThenCommandMod;

impl Mod for MessageThenCommandMod {
    fn namespace(&self) -> &str {
        "mtc"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.message(MessageDef::new(qn("mtc.go"), "Go."))?;
        registrar.command(idle("mtc.go"))
    }
}

/// Commands keep their registration order and are found by id.
#[test]
fn mods_register_in_order_and_resolve_by_id() {
    let registry = Registry::from_mods([&GeoMod as &dyn Mod]).unwrap();
    let ids: Vec<String> = registry.commands().map(|c| c.id.to_string()).collect();
    assert_eq!(ids, ["geo.add_note", "geo.never"]);
    assert_eq!(
        registry
            .command(&cmd("geo.add_note"))
            .map(|c| c.label.as_str()),
        Some("Add note")
    );
    assert_eq!(
        registry
            .namespaces()
            .map(Namespace::as_str)
            .collect::<Vec<_>>(),
        ["geo"]
    );
    assert!(
        registry
            .catalog()
            .kind(&KindId::parse("geo.note").unwrap())
            .is_some()
    );
}

/// A mod added twice, and a command registered twice, are refused.
#[test]
fn duplicate_mods_and_ids_are_rejected() {
    assert_eq!(
        Registry::from_mods([&GeoMod as &dyn Mod, &GeoMod]).err(),
        Some(RegistryError::DuplicateMod(Namespace::new("geo").unwrap()))
    );
    assert!(matches!(
        Registry::from_mods([&TwiceMod as &dyn Mod]),
        Err(RegistryError::Duplicate {
            what: "command",
            ..
        })
    ));
}

/// An id outside the registering mod's namespace is refused.
#[test]
fn a_mod_cannot_register_outside_its_namespace() {
    assert!(matches!(
        Registry::from_mods([&TrespassMod as &dyn Mod]),
        Err(RegistryError::OutsideNamespace { .. })
    ));
}

/// A mod with an invalid namespace is refused.
#[test]
fn a_bad_namespace_is_refused() {
    assert!(matches!(
        Registry::from_mods([&BadNameMod as &dyn Mod]),
        Err(RegistryError::InvalidNamespace { .. })
    ));
}

/// Registered messages are found by key, and each command's label is a message.
#[test]
fn messages_carry_english_text_and_every_command_label_is_one() {
    let registry = Registry::from_mods([&GeoMod as &dyn Mod]).unwrap();
    assert_eq!(
        registry
            .message(&qn("geo.refused"))
            .map(|m| m.english.as_str()),
        Some("The note was refused.")
    );
    assert_eq!(
        registry
            .message(&qn("geo.add_note"))
            .map(|m| m.english.as_str()),
        Some("Add note")
    );
    assert!(registry.message(&qn("geo.absent")).is_none());
    assert!(registry.messages().any(|m| m.key == qn("geo.never")));
}

/// A message key lies in the mod's namespace and is shared with no command, in either order.
#[test]
fn a_message_must_be_in_the_mod_namespace_and_unique_beside_commands() {
    assert!(matches!(
        Registry::from_mods([&ForeignMessageMod as &dyn Mod]),
        Err(RegistryError::OutsideNamespace { .. })
    ));
    assert!(matches!(
        Registry::from_mods([&CommandThenMessageMod as &dyn Mod]),
        Err(RegistryError::Duplicate {
            what: "message",
            ..
        })
    ));
    assert!(matches!(
        Registry::from_mods([&MessageThenCommandMod as &dyn Mod]),
        Err(RegistryError::Duplicate {
            what: "message",
            ..
        })
    ));
}

/// A schema of one bool parameter and no groups.
fn one_param() -> ParamSchema {
    ParamSchema::new(vec![ParamDef {
        name: ParamName::new("flag").unwrap(),
        label: "Flag".into(),
        ty: ParamType::Bool,
        default: None,
        help: String::new(),
    }])
    .unwrap()
}

/// Registers one kind or command, named by `what`, whose schema has a parameter. The schema
/// is grouped when `grouped` is true.
struct SchemaMod {
    what: &'static str,
    grouped: bool,
}

impl Mod for SchemaMod {
    fn namespace(&self) -> &str {
        "ug"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let schema = if self.grouped {
            one_param().grouped_as_options()
        } else {
            one_param()
        };
        match self.what {
            "kind" => registrar.kind(KindSchema {
                id: KindId::parse("ug.thing").unwrap(),
                label: "Thing".into(),
                params: schema,
            }),
            _ => registrar
                .command(CommandDef::new(cmd("ug.act"), "Act", |_, _| Ok(())).with_params(schema)),
        }
    }
}

/// A kind or command whose schema has parameters and no groups is refused, and is accepted
/// once grouped.
#[test]
fn a_kind_or_command_with_ungrouped_parameters_is_refused() {
    for (what, id) in [("kind", "ug.thing"), ("command", "ug.act")] {
        let ungrouped = SchemaMod {
            what,
            grouped: false,
        };
        assert_eq!(
            Registry::from_mods([&ungrouped as &dyn Mod]).unwrap_err(),
            RegistryError::UngroupedParams { id: id.into() },
            "{what}"
        );
        let grouped = SchemaMod {
            what,
            grouped: true,
        };
        assert!(
            Registry::from_mods([&grouped as &dyn Mod]).is_ok(),
            "{what}"
        );
    }
}
