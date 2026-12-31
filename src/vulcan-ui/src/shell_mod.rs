// SPDX-License-Identifier: GPL-3.0-only
//! The window's own commands: the workspaces, the panels, the command palette and the settings.
//!
//! A command body gets only the session, so each of these posts a request that the window takes
//! after the command ran.

use std::sync::{Arc, Mutex, PoisonError};

use vulcan_cmd::{
    CommandDef, CommandId, DockSide, Key, KeyChord, Mod, Modifiers, PanelDef, PanelId, Registrar,
    RegistryError,
};
use vulcan_graph::{
    ChoiceOption, ParamDef, ParamGroup, ParamName, ParamSchema, ParamType, ParamValues,
    QualifiedName, Value,
};

use crate::dock::Workspace;

/// The command that shows a workspace.
pub(crate) const CMD_WORKSPACE: &str = "workspace.show";

/// The command that puts the workspace's default layout back.
pub(crate) const CMD_RESET_LAYOUT: &str = "layout.reset";

/// The command that opens the command palette.
pub(crate) const CMD_FIND: &str = "app.find";

/// The command that opens the settings window.
pub(crate) const CMD_SETTINGS: &str = "app.settings";

/// The command that opens the Profiles window.
pub(crate) const CMD_PROFILES: &str = "app.profiles";

/// The command that closes the window, after the questions that closing asks.
pub(crate) const CMD_QUIT: &str = "app.quit";

/// The command that turns slicing by itself on or off.
pub(crate) const CMD_AUTO_SLICE: &str = "app.auto_slice";

/// The command that gives the panel focus to the next panel.
pub(crate) const CMD_FOCUS_NEXT: &str = "app.focus_next_panel";

/// The panel of the settings of the selected objects and step.
pub(crate) const PANEL_PROPERTIES: &str = "app.properties";

/// The name of the switch of `app.auto_slice`.
const PARAM_ON: &str = "on";

/// The name of the choice of `workspace.show`.
const PARAM_WORKSPACE: &str = "workspace";

/// Each panel that a command of its own shows or hides, with that command and the panel's name.
const TOGGLES: &[(&str, &str, &str)] = &[
    ("lists.objects", "layout.toggle_objects", "Objects"),
    ("lists.history", "layout.toggle_history", "History"),
    ("lists.steps", "layout.toggle_steps", "Steps"),
    ("lists.issues", "layout.toggle_issues", "Issues"),
    ("lists.tasks", "layout.toggle_tasks", "Tasks"),
    (PANEL_PROPERTIES, "layout.toggle_properties", "Settings"),
    ("preview.layer", "layout.toggle_layer", "Layer"),
    (
        "preview.settings",
        "layout.toggle_slice_settings",
        "Slice settings",
    ),
    ("preview.summary", "layout.toggle_summary", "Summary"),
    ("preview.peel", "layout.toggle_peel", "Peel"),
    ("support.rules", "layout.toggle_rules", "Rules"),
    ("support.edits", "layout.toggle_edits", "Hand edits"),
    #[cfg(feature = "profile")]
    ("profiler.main", "layout.toggle_profiler", "Profiler"),
];

/// Something a command asks the window to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WindowRequest {
    /// Show a workspace.
    Show(Workspace),
    /// Put the default layout back.
    ResetLayout,
    /// Show or hide a panel.
    Toggle(PanelId),
    /// Give the panel focus to the next panel.
    FocusNext,
    /// Open the command palette.
    Find,
    /// Open the settings window.
    Settings,
    /// Open the Profiles window.
    Profiles,
    /// Turn slicing by itself on or off.
    AutoSlice(bool),
    /// Close the window.
    Quit,
}

/// The requests not yet taken by the window, shared by the commands.
#[derive(Clone, Default)]
pub(crate) struct Bus(Arc<Mutex<Vec<WindowRequest>>>);

impl Bus {
    fn post(&self, request: WindowRequest) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request);
    }

    /// The requests posted since the last call, oldest first.
    pub(crate) fn take(&self) -> Vec<WindowRequest> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Each show-or-hide command and its panel.
pub(crate) fn toggles() -> impl Iterator<Item = (CommandId, PanelId)> {
    TOGGLES
        .iter()
        .map(|(panel, command, _)| (command_id(command), panel_id(panel)))
}

/// The engine mods of the window's commands, which post to `bus`.
pub(crate) fn window_mods(bus: &Bus) -> Vec<Box<dyn Mod>> {
    vec![
        Box::new(WorkspaceMod(bus.clone())),
        Box::new(LayoutMod(bus.clone())),
        Box::new(AppMod(bus.clone())),
    ]
}

struct WorkspaceMod(Bus);

impl Mod for WorkspaceMod {
    fn namespace(&self) -> &str {
        "workspace"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let bus = self.0.clone();
        let name = ParamName::new(PARAM_WORKSPACE).expect("a built-in name is valid");
        let options = [
            ("prepare", "Prepare"),
            ("support", "Support"),
            ("preview", "Preview"),
            ("graph", "Graph"),
        ]
        .into_iter()
        .map(|(id, label)| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .collect();
        let params = ParamSchema::new(vec![ParamDef {
            name: name.clone(),
            label: "Workspace".to_owned(),
            help: "The workspace to show.".to_owned(),
            ty: ParamType::Choice { options },
            default: None,
        }])
        .and_then(|schema| {
            schema.with_groups(vec![ParamGroup {
                id: QualifiedName::parse("workspace.choice").expect("the group id is qualified"),
                label: "Workspace".to_owned(),
                params: vec![name.clone()],
            }])
        })
        .expect("one parameter in one group");
        let command = CommandDef::new(
            command_id(CMD_WORKSPACE),
            "Workspace",
            move |_, params: &ParamValues| {
                let workspace = match params.get(&name) {
                    Some(Value::Choice(id)) if id == "support" => Workspace::Support,
                    Some(Value::Choice(id)) if id == "preview" => Workspace::Preview,
                    Some(Value::Choice(id)) if id == "graph" => Workspace::Graph,
                    _ => Workspace::Prepare,
                };
                bus.post(WindowRequest::Show(workspace));
                Ok(())
            },
        )
        .with_params(params)
        .with_choice_shortcut("prepare", chord("Mod+1"))
        .with_choice_shortcut("support", chord("Mod+2"))
        .with_choice_shortcut("preview", chord("Mod+3"))
        .with_choice_shortcut("graph", chord("Mod+4"));
        registrar.command(command)
    }
}

struct LayoutMod(Bus);

impl Mod for LayoutMod {
    fn namespace(&self) -> &str {
        "layout"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.command(request(
            &self.0,
            CMD_RESET_LAYOUT,
            "Reset layout",
            WindowRequest::ResetLayout,
        ))?;
        for (panel, command, name) in TOGGLES {
            let toggle = WindowRequest::Toggle(panel_id(panel));
            let label = format!("Toggle {name}");
            registrar.command(request(&self.0, command, &label, toggle))?;
        }
        Ok(())
    }
}

struct AppMod(Bus);

impl Mod for AppMod {
    fn namespace(&self) -> &str {
        "app"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let find = request(&self.0, CMD_FIND, "Find a command", WindowRequest::Find);
        registrar.command(find.with_shortcut(chord("Mod+K")))?;
        let next = request(
            &self.0,
            CMD_FOCUS_NEXT,
            "Focus next panel",
            WindowRequest::FocusNext,
        );
        let sixth = KeyChord::new(Key::Function(6), Modifiers::default())
            .expect("the sixth function key is a key");
        registrar.command(next.with_shortcut(sixth))?;
        registrar.command(request(
            &self.0,
            CMD_SETTINGS,
            "Preferences",
            WindowRequest::Settings,
        ))?;
        registrar.command(request(
            &self.0,
            CMD_PROFILES,
            "Profiles…",
            WindowRequest::Profiles,
        ))?;
        let quit = request(&self.0, CMD_QUIT, "Quit", WindowRequest::Quit);
        registrar.command(quit)?;
        registrar.command(auto_slice(&self.0))?;
        registrar.panel(PanelDef {
            id: panel_id(PANEL_PROPERTIES),
            label: "Settings".to_owned(),
            default_dock: DockSide::Right,
        })
    }
}

/// The command that turns slicing by itself on or off. It is internal: a person ticks it in the
/// preferences.
fn auto_slice(bus: &Bus) -> CommandDef {
    let bus = bus.clone();
    let name = ParamName::new(PARAM_ON).expect("a built-in name is valid");
    let params = ParamSchema::new(vec![ParamDef {
        name: name.clone(),
        label: "On".to_owned(),
        help: "Whether Preview slices by itself.".to_owned(),
        ty: ParamType::Bool,
        default: None,
    }])
    .and_then(|schema| {
        schema.with_groups(vec![ParamGroup {
            id: QualifiedName::parse("app.auto_slice_switch").expect("the group id is qualified"),
            label: "Auto slice".to_owned(),
            params: vec![name.clone()],
        }])
    })
    .expect("one parameter in one group");
    let command = CommandDef::new(
        command_id(CMD_AUTO_SLICE),
        "Auto slice",
        move |_, params: &ParamValues| {
            let on = params.get(&name) == Some(&Value::Bool(true));
            bus.post(WindowRequest::AutoSlice(on));
            Ok(())
        },
    );
    command.with_params(params).internal()
}

/// A command that posts `request` to `bus`.
fn request(bus: &Bus, id: &str, label: &str, request: WindowRequest) -> CommandDef {
    let bus = bus.clone();
    CommandDef::new(command_id(id), label, move |_, _| {
        bus.post(request.clone());
        Ok(())
    })
}

pub(crate) fn command_id(id: &str) -> CommandId {
    CommandId::parse(id).expect("a built-in command id is valid")
}

pub(crate) fn panel_id(id: &str) -> PanelId {
    PanelId::parse(id).expect("a built-in panel id is valid")
}

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).expect("a built-in shortcut is valid")
}
