// SPDX-License-Identifier: GPL-3.0-only
//! Commands, jobs and the session they run in: the registry of commands, parameter schemas,
//! keymaps and panels, and the interface a mod registers through.
//!
//! Every built-in feature registers through the same interface a mod uses.

mod answers;
mod camera;
mod command;
pub mod control;
mod delete;
pub mod engine;
mod files;
#[cfg(test)]
mod fixtures;
mod ids;
mod jobs;
mod keymap;
mod keys;
pub mod objects;
mod panel;
mod registry;
mod retire;
mod selection;
mod session;
mod shapes;
pub mod steps;

vulcan_prof::group!(pub(crate) CMD, "cmd");

pub use command::{
    AfterEditFn, CheckKind, CheckedFn, CommandBody, CommandContext, CommandDef, CommandError,
    CommandStatus, EnabledFn, InterfaceSettings, JobFn, PromptField, PromptFn, PromptLayout, RunFn,
    StartFn,
};
pub use delete::{DeleteFn, DeletePromptFn, DeleteRule};
pub use ids::{CommandId, PanelId};
pub use jobs::{
    JobFinish, JobId, JobInfo, JobPart, JobProgress, JobStart, JobState, JobWork, Jobs,
};
pub use keymap::{Action, Keymap, KeymapConflict};
pub use keys::{Key, KeyChord, KeyParseError, Modifiers, Platform};
pub use panel::{DockSide, PanelBuildFn, PanelContent, PanelDef, PanelItem};
pub use registry::{MessageDef, Mod, Registrar, Registry, RegistryBuilder, RegistryError};
pub use retire::recycle;
pub use selection::Selection;
pub use session::Session;
pub use shapes::{Problem, Shapes};
/// The names and values of a command's settings.
pub use vulcan_graph::{ParamName, ParamValues, Value};
