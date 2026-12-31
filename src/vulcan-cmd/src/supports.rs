// SPDX-License-Identifier: AGPL-3.0-only
//! The commands on the supports of models. The kinds of the support steps are registered with
//! those of every other step, and their items are changed by the `step.` item commands.

use vulcan_graph::{ParamDef, ParamType, ParamValues, Value};

use crate::command::{command_id, schema, setting};
use crate::profiles::SharedLibrary;
use crate::{
    CommandContext, CommandDef, CommandError, DockSide, Mod, PanelDef, PanelId, Registrar,
    RegistryError,
};

pub mod ghost;
mod hand;
pub mod read;
pub(crate) mod rules;
#[cfg(test)]
mod tests;
mod under;

/// The panels of the Support workspace, which the window draws: the id, name and side of each.
const PANELS: [(&str, &str, DockSide); 2] = [
    ("support.rules", "Rules", DockSide::Right),
    ("support.edits", "Hand edits", DockSide::Bottom),
];

/// Registers the `support` commands and panels.
pub(crate) struct SupportMod {
    /// The saved profiles, which hold the rule lists and the support types.
    pub(crate) library: SharedLibrary,
}

/// The body of a command that reads or writes the saved profiles.
type Run = fn(&mut CommandContext<'_>, &SharedLibrary, &ParamValues) -> Result<(), CommandError>;

impl Mod for SupportMod {
    fn namespace(&self) -> &str {
        "support"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        for (id, label, default_dock) in PANELS {
            registrar.panel(PanelDef {
                id: PanelId::parse(id).expect("a built-in panel id is valid"),
                label: label.to_owned(),
                default_dock,
            })?;
        }
        let models = setting(
            "models",
            "Models",
            ParamType::RefList { kinds: Vec::new() },
            Some(Value::RefList(Vec::new())),
            "The models that get supports; empty for the selected ones.",
        );
        let library = SharedLibrary::clone(&self.library);
        let add = CommandDef::new(
            command_id("support.add"),
            "Add supports",
            move |context, params| rules::add(context, &library, params),
        );
        registrar.command(add.with_params(schema(vec![models])))?;

        let name = || line("name", "Name", "The name of the list or the type.");
        let commands: [(&str, &str, Run, Vec<ParamDef>); 4] = [
            (
                "support.use_rules",
                "Use rule list",
                rules::use_rules,
                vec![step(), name()],
            ),
            (
                "support.save_rules",
                "Save rule list",
                rules::save_rules,
                vec![step(), name()],
            ),
            (
                "support.use_type",
                "Use support type",
                rules::use_type,
                vec![step(), rule(), name()],
            ),
            (
                "support.save_type",
                "Save support type",
                rules::save_type,
                vec![
                    step(),
                    line("type", "Support type", "The name of a type of the step."),
                    name(),
                ],
            ),
        ];
        // Internal: each needs settings that no person types.
        for (id, label, run, settings) in commands {
            let library = SharedLibrary::clone(&self.library);
            let command = CommandDef::new(command_id(id), label, move |context, params| {
                run(context, &library, params)
            });
            registrar.command(command.with_params(schema(settings)).internal())?;
        }
        hand::register(registrar, &self.library)?;
        under::register(registrar, &self.library)?;
        Ok(())
    }
}

/// The `step` setting.
fn step() -> ParamDef {
    let ty = ParamType::Ref {
        kinds: Vec::new(),
        optional: true,
    };
    let help = "The Supports step; empty for the selected one.";
    setting("step", "Step", ty, Some(Value::Ref(None)), help)
}

/// The `item` setting: a rule of the step.
fn rule() -> ParamDef {
    let ty = ParamType::Int {
        min: 1,
        max: i64::MAX,
    };
    setting("item", "Rule", ty, None, "The number of the rule.")
}

/// A required line of text.
fn line(id: &str, label: &str, help: &str) -> ParamDef {
    let ty = ParamType::Text {
        multiline: false,
        max_chars: 255,
    };
    setting(id, label, ty, None, help)
}
