// SPDX-License-Identifier: GPL-3.0-only
//! Commands, jobs and the session they run in: the registry of commands, parameter schemas,
//! keymaps and panels, and the interface a mod registers through.
//!
//! Every built-in feature registers through the same interface a mod uses.

mod answers;
mod attached;
mod balance;
mod camera;
pub mod checks;
mod clip;
mod command;
pub mod control;
pub mod engine;
mod files;
#[cfg(test)]
mod fixtures;
pub mod ghosts;
mod ids;
mod issues;
mod jobs;
mod keymap;
mod keys;
mod mesh_facts;
pub mod objects;
mod panel;
pub mod plate;
mod problems;
mod profiles;
mod registry;
mod selection;
mod session;
pub mod shape;
mod shapes;
mod skinned;
pub mod slice;
pub mod steps;
pub mod supports;

vulcan_prof::group!(pub(crate) CMD, "cmd");

pub use balance::Balance;
pub use command::{
    CheckKind, CommandBody, CommandContext, CommandDef, CommandError, CommandStatus, EnabledFn,
    JobFn, RunFn,
};
pub use ids::{CommandId, PanelId};
pub use issues::{
    Issue, IssueKind, IssueList, IssueShape, IssueSize, LayerHeights, ListRow, SPARE_PX,
};
pub use jobs::{
    JobFinish, JobId, JobInfo, JobKind, JobPart, JobProgress, JobStart, JobState, JobWork, Jobs,
};
pub use keymap::{Action, KeyLimit, Keymap, KeymapConflict};
pub use keys::{Key, KeyChord, KeyParseError, Modifiers, Platform};
pub use mesh_facts::MeshFacts;
pub use panel::{DockSide, PanelDef};
pub use registry::{MessageDef, Mod, Registrar, Registry, RegistryBuilder, RegistryError};
pub use selection::Selection;
pub use session::{
    IssueSort, IssueView, LayerCompare, LayerFilter, LayerOutline, LayerView, PeelValue, Session,
    SummaryPage, SupportSelection,
};
pub use shapes::{Fix, FixAct, Problem, SUPPORT_COLOUR, Shapes, model_colour};
/// The names and values of a command's settings.
pub use vulcan_graph::{ParamName, ParamValues, Value};
/// The formats of model files, which the file's ending names.
pub use vulcan_io::Format;
/// Moving a file or a folder to the recycle bin, and writing a file whole or not at all.
pub use vulcan_io::{recycle, write_beside};
pub use vulcan_ops::paint_marks;
/// What the layers of a slice weigh on the film, and how much they change from one to the next.
pub use vulcan_resin::checks::{Changes, LayerFigure, PullVolume, RiskLevel, changes, risk_level};
/// Whether a print file states how its printer moves.
pub use vulcan_resin::print::states_movement;
