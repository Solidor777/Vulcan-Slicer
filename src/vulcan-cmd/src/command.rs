// SPDX-License-Identifier: GPL-3.0-only
//! Commands: named actions that change the project through recorded edits.
//!
//! A command is the only way code outside this crate edits the project. Everything one run of a
//! command edits becomes one history entry, labelled with the message keyed by the command's id.
//! A job command does its work on a worker first and edits when the work is done.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vulcan_graph::project::{LoadWarning, ViewState};
use vulcan_graph::{
    EditError, Editor, GestureId, Message, ObjectId, ParamName, ParamSchema, ParamValues,
    QualifiedName, SchemaError, Transaction, Value,
};

use crate::{CommandId, JobStart, JobWork, KeyChord, PanelId, Selection, Session, Shapes};

/// Decides from the session whether a command can run now.
pub type EnabledFn = Arc<dyn Fn(&Session) -> bool + Send + Sync>;

/// The kind of mark a command's menu entry carries while its check holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckKind {
    /// A check box: the command switches something on or off.
    Toggle,
    /// The radio mark of a group: the command picks one of several exclusive choices.
    Choice,
}

/// A rule the registry runs inside every command edit, after the command's own changes and in
/// registration order. Its changes join the command's history entry, and an error from it rolls
/// the whole edit back. Undo and redo do not run rules.
pub type AfterEditFn = Arc<dyn Fn(&mut Transaction<'_>) -> Result<(), CommandError> + Send + Sync>;

/// Decides from the session whether a command's check is on.
pub type CheckedFn = Arc<dyn Fn(&Session) -> bool + Send + Sync>;

/// The body of a command that finishes at once. It gets the parameters resolved against the
/// command's schema.
pub type RunFn =
    Arc<dyn Fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError> + Send + Sync>;

/// The start of a job command: it reads what the work needs, on the owning thread, and returns
/// the work. It gets the parameters resolved against the command's schema.
pub type JobFn =
    Arc<dyn Fn(&JobStart<'_>, &ParamValues) -> Result<JobWork, CommandError> + Send + Sync>;

/// What a command does when it runs.
#[derive(Clone)]
pub enum CommandBody {
    /// Finishes at once.
    Quick(RunFn),
    /// Works on a worker and finishes later.
    Job(JobFn),
}

/// Interface settings a command's prompt can read before it opens: named values in stored units
/// (lengths in millimetres) and the length of the unit the interface shows lengths in.
#[derive(Debug, Clone, PartialEq)]
pub struct InterfaceSettings {
    /// The values by name.
    values: BTreeMap<String, Value>,
    /// The length of one display length unit, in millimetres.
    length_unit_mm: f64,
}

impl InterfaceSettings {
    /// Settings with no values, for an interface that shows lengths in a unit of
    /// `length_unit_mm` millimetres.
    pub fn new(length_unit_mm: f64) -> InterfaceSettings {
        InterfaceSettings {
            values: BTreeMap::new(),
            length_unit_mm,
        }
    }

    /// These settings with `value` stored under `name`, replacing an earlier value of that name.
    pub fn with(mut self, name: &str, value: Value) -> InterfaceSettings {
        self.values.insert(name.to_owned(), value);
        self
    }

    /// The value stored under `name`, if any.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    /// `millimetres` as a number of display length units.
    pub fn to_display_length(&self, millimetres: f64) -> f64 {
        millimetres / self.length_unit_mm
    }
}

/// Proposes the values a command's parameter prompt opens with in place of the parameters'
/// defaults, from the session and the interface settings. A parameter the returned map does not
/// name keeps its default.
pub type StartFn = fn(&Session, &InterfaceSettings) -> ParamValues;

/// One parameter a command's parameter prompt shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptField {
    /// The name of the parameter.
    pub name: String,
    /// The ids of the choice options the prompt offers, in the schema's order, or `None` to offer
    /// every option. Ignored for a parameter that is not a choice, and for a list that names no
    /// option of the parameter.
    pub choices: Option<Vec<String>>,
}

impl PromptField {
    /// A field for the parameter `name` that offers every option it has.
    pub fn new(name: &str) -> PromptField {
        PromptField {
            name: name.to_owned(),
            choices: None,
        }
    }

    /// Limits the options the prompt offers to the ones with the ids `ids`.
    pub fn with_choices(mut self, ids: &[&str]) -> PromptField {
        self.choices = Some(ids.iter().map(|id| (*id).to_owned()).collect());
        self
    }
}

/// The parameter prompt a command asks for before a run: the fields it shows. Every parameter
/// not listed takes its default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptLayout {
    /// The parameters the prompt shows, in the order the schema lists them.
    pub fields: Vec<PromptField>,
}

impl PromptLayout {
    /// A prompt that shows `fields`.
    pub fn new(fields: Vec<PromptField>) -> PromptLayout {
        PromptLayout { fields }
    }
}

/// Decides from the session whether a command's parameter prompt opens before a run, and what it
/// shows: `None` runs the command at once with every parameter at its default, and `Some` opens a
/// prompt with the returned fields.
pub type PromptFn = fn(&Session) -> Option<PromptLayout>;

/// The definition of one command.
#[derive(Clone)]
pub struct CommandDef {
    /// The command's id. It is also the key of the message that holds the label.
    pub id: CommandId,
    /// The command's English text, shown in menus and as the undo label.
    pub label: String,
    /// The shortcut the command has until the user changes it.
    pub default_shortcut: Option<KeyChord>,
    /// The shortcuts that run the command with its choice setting set, each as the option's id
    /// and its chord.
    pub choice_shortcuts: Vec<(String, KeyChord)>,
    /// The panel the command's shortcuts are limited to, when it has one: a shortcut of the command
    /// acts only while that panel is the key panel, and there wins over an unlimited shortcut on the
    /// same chord. The limit belongs to the command, so rebinding a shortcut keeps it.
    pub shortcut_panel: Option<PanelId>,
    /// The parameters a run takes.
    pub params: ParamSchema,
    /// Whether the command can run now.
    pub enabled: EnabledFn,
    /// The body of the command.
    pub body: CommandBody,
    /// Whether only interface code and scripts run the command. Menus, the command palette and
    /// the keymap editor leave an internal command out, since its parameters are ones a user
    /// cannot type.
    pub internal: bool,
    /// Whether the command turns a tool mode on or off: a state the program stays in until it is
    /// turned off, not a one-off action. A program driving the interface lists these as tools.
    pub tool_mode: bool,
    /// Decides whether the parameter prompt opens and what it shows, when the command decides that
    /// itself. Without it the prompt opens when a parameter has no default.
    pub prompt: Option<PromptFn>,
    /// Proposes the values the parameter prompt opens with, from the interface settings. It runs
    /// only when the parameter prompt opens; a command that runs without a prompt never calls it.
    pub start: Option<StartFn>,
    /// The kind of mark the command's entry carries and the test for whether it is on, when the
    /// command has a check.
    pub checked: Option<(CheckKind, CheckedFn)>,
    /// The key of the message that says why the command is disabled, when it declares one.
    pub disabled_reason: Option<QualifiedName>,
}

impl CommandDef {
    /// A command that finishes at once, is always enabled, has no shortcut and no parameters, and
    /// is not internal.
    pub fn new(
        id: CommandId,
        label: &str,
        run: impl Fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError>
        + Send
        + Sync
        + 'static,
    ) -> CommandDef {
        CommandDef::with_body(id, label, CommandBody::Quick(Arc::new(run)))
    }

    /// A job command with the same defaults as `new`.
    pub fn job(
        id: CommandId,
        label: &str,
        start: impl Fn(&JobStart<'_>, &ParamValues) -> Result<JobWork, CommandError>
        + Send
        + Sync
        + 'static,
    ) -> CommandDef {
        CommandDef::with_body(id, label, CommandBody::Job(Arc::new(start)))
    }

    /// A command with the body `body` and every other field at its default.
    fn with_body(id: CommandId, label: &str, body: CommandBody) -> CommandDef {
        CommandDef {
            id,
            label: label.to_owned(),
            default_shortcut: None,
            choice_shortcuts: Vec::new(),
            shortcut_panel: None,
            params: ParamSchema::empty(),
            enabled: Arc::new(|_| true),
            body,
            internal: false,
            tool_mode: false,
            prompt: None,
            start: None,
            checked: None,
            disabled_reason: None,
        }
    }

    /// Marks the command as internal: run by interface code and scripts, and left out of
    /// menus, the command palette and the keymap editor.
    pub fn internal(mut self) -> CommandDef {
        self.internal = true;
        self
    }

    /// Marks the command as one that turns a tool mode on or off.
    pub fn as_tool_mode(mut self) -> CommandDef {
        self.tool_mode = true;
        self
    }

    /// Sets the function that decides whether the parameter prompt opens before a run and which
    /// fields and choices it shows.
    pub fn with_prompt(mut self, prompt: PromptFn) -> CommandDef {
        self.prompt = Some(prompt);
        self
    }

    /// Sets the function that proposes the values the parameter prompt opens with. It runs only
    /// when the parameter prompt opens.
    pub fn with_start(mut self, start: StartFn) -> CommandDef {
        self.start = Some(start);
        self
    }

    /// Sets the default shortcut.
    pub fn with_shortcut(mut self, chord: KeyChord) -> CommandDef {
        self.default_shortcut = Some(chord);
        self
    }

    /// Adds a shortcut that runs the command with its choice setting set to `option`.
    pub fn with_choice_shortcut(mut self, option: &str, chord: KeyChord) -> CommandDef {
        self.choice_shortcuts.push((option.to_owned(), chord));
        self
    }

    /// Limits the command's shortcuts to the panel `panel`.
    pub fn with_shortcut_panel(mut self, panel: PanelId) -> CommandDef {
        self.shortcut_panel = Some(panel);
        self
    }

    /// Sets the parameters a run takes.
    pub fn with_params(mut self, params: ParamSchema) -> CommandDef {
        self.params = params;
        self
    }

    /// Sets the test for whether the command can run now.
    pub fn with_enabled(
        mut self,
        enabled: impl Fn(&Session) -> bool + Send + Sync + 'static,
    ) -> CommandDef {
        self.enabled = Arc::new(enabled);
        self
    }

    /// Gives the command a check of kind `kind` that is on while `checked` returns true.
    pub fn with_checked(
        mut self,
        kind: CheckKind,
        checked: impl Fn(&Session) -> bool + Send + Sync + 'static,
    ) -> CommandDef {
        self.checked = Some((kind, Arc::new(checked)));
        self
    }

    /// Sets the test for whether the command can run now, and the key of the message that says
    /// why it cannot while the test fails.
    pub fn with_enabled_because(
        mut self,
        enabled: impl Fn(&Session) -> bool + Send + Sync + 'static,
        reason: QualifiedName,
    ) -> CommandDef {
        self.enabled = Arc::new(enabled);
        self.disabled_reason = Some(reason);
        self
    }
}

impl fmt::Debug for CommandDef {
    /// Prints the id and the label; the closures have no text form.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandDef")
            .field("id", &self.id)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// What a menu or palette shows for one command now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandStatus {
    /// The command's id, which is also the key of its label's message.
    pub id: CommandId,
    /// The command's English text, for use when no translation has the key.
    pub label: String,
    /// A chord that runs the command, normalized for the session's platform.
    pub shortcut: Option<KeyChord>,
    /// Whether the command can run now.
    pub enabled: bool,
}

/// The key of the message that carries a ready English sentence in its `text` value.
pub(crate) const ERROR_MESSAGE: &str = "command.error";

/// The message that shows `text`, one plain English sentence, as it is.
pub(crate) fn plain(text: String) -> Message {
    let key = QualifiedName::parse(ERROR_MESSAGE).expect("the key is a qualified name");
    let name = ParamName::new("text").expect("the name is a parameter name");
    Message::new(key).with_arg(name, Value::Text(text))
}

/// Why a command did not run, or failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CommandError {
    /// No command has the id.
    #[error("There is no command {0}.")]
    UnknownCommand(CommandId),
    /// The command cannot run now.
    #[error("The command {command} cannot run now.")]
    Disabled {
        /// The command.
        command: CommandId,
        /// Why it cannot run.
        reason: Message,
    },
    /// The parameters do not fit the command's schema.
    #[error("A setting is not valid: {0}.")]
    Params(SchemaError),
    /// The command needs the project's file path and the project has none.
    #[error("The project has no file yet.")]
    NoPath,
    /// The project has changes that the command would lose, and the run did not allow that.
    #[error("The project has unsaved changes.")]
    UnsavedChanges,
    /// An edit was refused.
    #[error("The change could not be made: {0}.")]
    Edit(EditError),
    /// The operating system refused a file operation.
    #[error("The file {} could not be used: {message}.", .path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// The operating system's own error text.
        message: String,
    },
    /// The command itself refused. The message is in the namespace of the command's mod.
    #[error("The command failed: {}.", .0.key())]
    Failed(Message),
}

impl CommandError {
    /// The error as the message a person is shown.
    pub fn message(&self) -> Message {
        match self {
            CommandError::Failed(message) => message.clone(),
            CommandError::Disabled { reason, .. } => reason.clone(),
            other => plain(other.to_string()),
        }
    }
}

impl From<EditError> for CommandError {
    fn from(error: EditError) -> CommandError {
        CommandError::Edit(error)
    }
}

/// What a running command changes in the session besides the project. The session applies it
/// only when the run succeeds.
#[derive(Debug, Default)]
pub(crate) struct SessionChanges {
    /// The new selection.
    pub(crate) selection: Option<Selection>,
    /// The new selected step.
    pub(crate) selected_step: Option<Option<ObjectId>>,
    /// The new view state.
    pub(crate) view: Option<ViewState>,
    /// The steps to show, each as a model and the step or none, in the order asked.
    pub(crate) shown: Vec<(ObjectId, Option<ObjectId>)>,
}

/// What a running command works with: the session, the evaluated shapes, and the label and
/// gesture of this run.
///
/// Selection, selected step, shown steps, open folds and camera poses are not edits: they make no
/// history entry, and they change only when the run succeeds.
pub struct CommandContext<'a> {
    /// The session the command runs in.
    session: &'a mut Session,
    /// The evaluated shapes.
    shapes: &'a dyn Shapes,
    /// The history label of this run.
    label: Message,
    /// The gesture the edits of this run belong to.
    gesture: GestureId,
    /// What to change in the session after the run.
    changes: SessionChanges,
}

impl fmt::Debug for CommandContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandContext")
            .field("session", &self.session)
            .field("label", &self.label)
            .field("gesture", &self.gesture)
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

impl<'a> CommandContext<'a> {
    /// The context of one run of the command `id`.
    pub(crate) fn new(
        session: &'a mut Session,
        shapes: &'a dyn Shapes,
        id: &CommandId,
        gesture: Option<GestureId>,
    ) -> CommandContext<'a> {
        CommandContext {
            session,
            shapes,
            label: Message::new(id.name().clone()),
            gesture: gesture.unwrap_or_else(GestureId::fresh),
            changes: SessionChanges::default(),
        }
    }

    /// The session and the changes the run asked for.
    pub(crate) fn into_parts(self) -> (&'a mut Session, SessionChanges) {
        (self.session, self.changes)
    }

    /// The session the command runs in.
    pub fn session(&self) -> &Session {
        self.session
    }

    /// The evaluated shapes.
    pub fn shapes(&self) -> &dyn Shapes {
        self.shapes
    }

    /// The history label of this run: the message keyed by the command's id.
    pub fn label(&self) -> &Message {
        &self.label
    }

    /// Runs `f` and every registered after-edit rule as one recorded edit of the project and
    /// returns the result of `f`.
    ///
    /// When `f` or a rule fails, everything the edit did is rolled back. Every edit of one run
    /// joins the same history entry.
    pub fn edit<R>(
        &mut self,
        f: impl FnOnce(&mut Transaction<'_>) -> Result<R, CommandError>,
    ) -> Result<R, CommandError> {
        let registry = Arc::clone(self.session.registry());
        let (label, gesture) = (&self.label, self.gesture);
        self.session
            .editor_mut()
            .edit(label, Some(gesture), |transaction| {
                let result = f(transaction)?;
                vulcan_prof::scope!(crate::CMD, "after_edit");
                for rule in registry.after_edit_rules() {
                    rule(transaction)?;
                }
                Ok(result)
            })
    }

    /// The editor of the project, for undo, redo, history jumps and the saved mark.
    pub fn editor_mut(&mut self) -> &mut Editor {
        self.session.editor_mut()
    }

    /// The file path of the project, if it has one.
    pub fn path(&self) -> Option<&Path> {
        self.session.path()
    }

    /// Sets the file path of the project.
    pub fn set_path(&mut self, path: PathBuf) {
        self.session.set_path(path);
    }

    /// Replaces the project at once, as `Session::set_project` does.
    pub fn set_project(
        &mut self,
        editor: Editor,
        path: Option<PathBuf>,
        view: ViewState,
        load_warnings: Vec<LoadWarning>,
    ) {
        self.session.set_project(editor, path, view, load_warnings);
    }

    /// Sets the selection after the run. A later call replaces an earlier one.
    pub fn set_selection(&mut self, selection: Selection) {
        self.changes.selection = Some(selection);
    }

    /// Sets the selected step, or none, after the run. A later call replaces an earlier one.
    pub fn select_step(&mut self, step: Option<ObjectId>) {
        self.changes.selected_step = Some(step);
    }

    /// Makes `model` show `step` after the run, or show as usual with `None`.
    pub fn show_step(&mut self, model: ObjectId, step: Option<ObjectId>) {
        self.changes.shown.push((model, step));
    }

    /// Sets the camera poses, open folds and shown steps after the run, before the calls of
    /// `show_step` apply. A later call replaces an earlier one.
    pub fn set_view_state(&mut self, view: ViewState) {
        self.changes.view = Some(view);
    }
}
