// SPDX-License-Identifier: AGPL-3.0-only
//! Choosing the selected objects and the selected step.

use vulcan_graph::{ParamType, Value};

use super::{command_id, given_objects, given_ref, is_node, schema, setting};
use crate::{CommandDef, Mod, Registrar, RegistryError, Selection};

/// The selection commands.
#[derive(Debug, Clone, Copy, Default)]
pub struct SelectMod;

impl Mod for SelectMod {
    fn namespace(&self) -> &str {
        "select"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let objects = setting(
            "objects",
            "Objects",
            ParamType::RefList { kinds: Vec::new() },
            Some(Value::RefList(Vec::new())),
            "What to select.",
        );
        let step = setting(
            "step",
            "Step",
            ParamType::Ref {
                kinds: Vec::new(),
                optional: true,
            },
            Some(Value::Ref(None)),
            "The step to select.",
        );
        registrar.command(
            CommandDef::new(command_id("select.set"), "Select", |context, params| {
                let ids = given_objects(params).iter().copied();
                context.set_selection(Selection::from_ids(ids));
                context.select_step(given_ref(params, "step"));
                Ok(())
            })
            .with_params(schema(vec![objects, step])),
        )?;
        registrar.command(CommandDef::new(
            command_id("select.all"),
            "Select all",
            |context, _params| {
                let document = context.session().editor().document();
                let nodes: Vec<_> = document
                    .objects()
                    .map(|object| object.id())
                    .filter(|&id| is_node(document, id))
                    .collect();
                context.set_selection(Selection::from_ids(nodes));
                Ok(())
            },
        ))?;
        registrar.command(CommandDef::new(
            command_id("select.none"),
            "Select nothing",
            |context, _params| {
                context.set_selection(Selection::new());
                context.select_step(None);
                Ok(())
            },
        ))
    }
}
