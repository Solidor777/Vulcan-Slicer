// SPDX-License-Identifier: GPL-3.0-only
//! Invoking a command: the system file pickers and the prompt that asks for the parameters a
//! command lacks.
//!
//! A missing file path is asked for through a picker when there is one, and any other missing
//! parameter through a prompt generated from the command's schema.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::task::Poll;

use egui::text::{CCursor, CCursorRange};
use egui::{Context, Response};
use glam::DVec3;
use vulcan_cmd::plate::file_ending;
use vulcan_cmd::{CommandDef, CommandId, Format, Session};
use vulcan_graph::{Document, ParamDef, ParamName, ParamSchema, ParamType, ParamValues, Value};

use crate::asks::Field;
use crate::editors::{colour_picker, holds_focus, names_its_axes, show_field, with_help};
use crate::properties::slice_step;
use crate::status::file_title;
use crate::strings::define_texts;
use crate::{EditorEnv, FieldValue, ParamChange, ParamEdit, Strings};

#[cfg(test)]
mod tests;

define_texts! {
    pub(crate) enum PromptText {
        Run => "prompt.run" = "OK",
        Cancel => "prompt.cancel" = "Cancel",
        Browse => "prompt.browse" = "Browse",
        Missing => "prompt.missing" = "{param} is needed.",
    }
}

define_texts! {
    pub(crate) enum KindText {
        Models => "kind.models" = "3D models",
        Stl => "kind.stl" = "STL",
        Obj => "kind.obj" = "OBJ",
        Ply => "kind.ply" = "PLY",
        ThreeMf => "kind.three_mf" = "3MF",
        Amf => "kind.amf" = "AMF",
        Fbx => "kind.fbx" = "FBX",
        Project => "kind.project" = "Vulcan project",
        Print => "kind.print" = "Print file",
        Profile => "kind.profile" = "Profile file",
        Picture => "kind.picture" = "PNG picture",
        Text => "kind.text" = "Text file",
    }
}

/// How long the window waits before it looks again at a file picker that is still open. Frames
/// stop when nothing changes, so the shell asks for the next one; 100 ms is the longest an answer
/// waits to be noticed.
pub(crate) const PICK_POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// A file picker the shell opened for a command and is waiting on.
pub(crate) struct PickInFlight {
    /// The picker's answer, once it comes.
    pub(crate) pick: PendingPick,
    /// The command that gets the chosen path.
    pub(crate) command: CommandId,
    /// The name of the path parameter the answer fills.
    pub(crate) param: ParamName,
    /// The settings the command gets besides the path.
    pub(crate) given: ParamValues,
}

/// The source of the interface id of the parameter prompt.
const PROMPT_ID: &str = "param_prompt";

/// The answer of a file picker that is still open.
///
/// The shell polls it once per frame, so the window keeps drawing and answering input while the
/// user chooses. It resolves to the chosen path, or to `None` when the user cancelled or the
/// picker could not open.
#[derive(Debug)]
pub struct PendingPick<T = PathBuf> {
    /// Where the picker's answer arrives.
    answer: Receiver<Option<T>>,
}

/// The sending end of a [`PendingPick`], held by whatever runs the picker.
///
/// Dropping it without sending resolves the pick as cancelled.
#[derive(Debug)]
pub struct PickReply<T = PathBuf> {
    /// Where the answer goes.
    sender: Sender<Option<T>>,
}

impl<T> PendingPick<T> {
    /// A pick with its sending end. The answer arrives from any thread.
    pub fn channel() -> (PickReply<T>, PendingPick<T>) {
        let (sender, answer) = mpsc::channel();
        (PickReply { sender }, PendingPick { answer })
    }

    /// A pick that has already been answered with `answer`.
    pub fn answered(answer: Option<T>) -> PendingPick<T> {
        let (reply, pending) = PendingPick::channel();
        reply.send(answer);
        pending
    }

    /// The answer, once the picker has given it. A picker that vanished without answering counts
    /// as cancelled. The answer is given once: ask again after `Ready` and the pick is cancelled.
    pub fn poll(&self) -> Poll<Option<T>> {
        match self.answer.try_recv() {
            Ok(answer) => Poll::Ready(answer),
            Err(TryRecvError::Empty) => Poll::Pending,
            Err(TryRecvError::Disconnected) => Poll::Ready(None),
        }
    }
}

impl<T> PickReply<T> {
    /// Gives the picker's answer: what was chosen, or `None` when the user cancelled.
    pub fn send(self, answer: Option<T>) {
        // A closed receiver means the shell no longer waits for this answer.
        self.sender.send(answer).ok();
    }
}

/// One kind of file a picker offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileKind {
    /// The name a person reads, without endings.
    pub name: String,
    /// The file endings of the kind, without the dot.
    pub extensions: Vec<String>,
}

/// The kinds a picker offers for files with `extensions`: for model files all of them together
/// and then each format alone, else the one kind the endings name. None for no endings.
pub(crate) fn file_kinds(strings: &Strings, extensions: &[String]) -> Vec<FileKind> {
    let kind = |text: KindText, extensions: Vec<String>| FileKind {
        name: strings.text(text).to_owned(),
        extensions,
    };
    let offers = |ending: &str| extensions.iter().any(|extension| extension == ending);
    let mut models = Format::ALL.iter().flat_map(|format| format.extensions());
    if models.all(|ending| offers(ending)) {
        let alone = Format::ALL.map(|format| {
            let text = match format {
                Format::Stl => KindText::Stl,
                Format::Obj => KindText::Obj,
                Format::Ply => KindText::Ply,
                Format::ThreeMf => KindText::ThreeMf,
                Format::Amf => KindText::Amf,
                Format::Fbx => KindText::Fbx,
            };
            let endings = format.extensions().iter();
            kind(text, endings.map(|&ending| ending.to_owned()).collect())
        });
        let all = kind(KindText::Models, extensions.to_vec());
        return std::iter::once(all).chain(alone).collect();
    }
    if extensions.is_empty() {
        return Vec::new();
    }
    let text = if offers("vulcan") {
        KindText::Project
    } else if offers("json") {
        KindText::Profile
    } else if offers("png") {
        KindText::Picture
    } else if offers("txt") {
        KindText::Text
    } else {
        KindText::Print
    };
    vec![kind(text, extensions.to_vec())]
}

/// The system file pickers.
///
/// The shell calls a provider when the only parameter a command lacks is a file path, and when
/// the user presses the browse button of a path row in a parameter prompt. A call returns at once
/// with a [`PendingPick`] and never blocks the window; the shell polls the pick each frame. The
/// answer is `None` when the user cancelled.
pub trait FileDialogs {
    /// Starts asking the user for an existing file to read. `title` names the command, and
    /// `kinds` are the kinds of file to offer, the first chosen; none offers every file.
    fn pick_open(&self, title: &str, kinds: &[FileKind]) -> PendingPick;

    /// Starts asking the user for existing files to read, any number of them.
    fn pick_open_many(&self, title: &str, kinds: &[FileKind]) -> PendingPick<Vec<PathBuf>>;

    /// Starts asking the user for a file to write. `suggested_name` is the file name the picker
    /// starts with.
    fn pick_save(&self, title: &str, kinds: &[FileKind], suggested_name: &str) -> PendingPick;
}

/// Starts the picker a path parameter of type `ty` asks for, or `None` when `ty` is not a path.
pub(crate) fn start_pick(
    dialogs: &dyn FileDialogs,
    title: &str,
    ty: &ParamType,
    strings: &Strings,
    session: &Session,
    named: Option<&str>,
) -> Option<PendingPick> {
    let ParamType::FilePath { save, extensions } = ty else {
        return None;
    };
    let kinds = file_kinds(strings, extensions);
    Some(if *save {
        // What is exported under a name of its own is offered under that name.
        let suggested = match (named, extensions.first()) {
            (Some(named), Some(first)) => format!("{named}.{first}"),
            _ => suggested_name(strings, session, extensions),
        };
        dialogs.pick_save(title, &kinds, &suggested)
    } else {
        dialogs.pick_open(title, &kinds)
    })
}

/// Narrows the print file that `def` saves to the ending of the plate's machine, so that a picker
/// offers that ending alone and a name typed without one gets it. Other commands stay as they are.
pub(crate) fn offer_machine_ending(def: &mut CommandDef, document: &Document) {
    if def.id.to_string() != "slice.save" {
        return;
    }
    let ending = slice_step(document).and_then(|(plate, _)| file_ending(document, plate));
    let Some(ending) = ending else {
        return;
    };
    let mut defs = def.params.defs().to_vec();
    for param in &mut defs {
        if let ParamType::FilePath {
            save: true,
            extensions,
        } = &mut param.ty
        {
            *extensions = vec![ending.clone()];
        }
    }
    def.params = ParamSchema::new(defs)
        .and_then(|schema| schema.with_groups(def.params.groups().to_vec()))
        .expect("the command's own settings with another ending");
}

/// The file name a save picker starts with: the project's file name when `extensions` offer its
/// ending, else its stem, or the untitled text with no file, with the first of `extensions`.
pub(crate) fn suggested_name(
    strings: &Strings,
    session: &Session,
    extensions: &[String],
) -> String {
    let title = file_title(strings, session.path());
    let Some(first) = extensions.first() else {
        return title;
    };
    let Some(path) = session.path() else {
        return format!("{title}.{first}");
    };
    let offered = path.extension().is_some_and(|ending| {
        let mut offered = extensions.iter();
        offered.any(|extension| ending.eq_ignore_ascii_case(extension))
    });
    match path.file_stem() {
        Some(stem) if !offered => format!("{}.{first}", stem.to_string_lossy()),
        _ => title,
    }
}

/// Gives each path of `params` that `schema` declares as a file to write, and that has no
/// extension, the first extension the schema offers.
pub(crate) fn add_save_extensions(schema: &ParamSchema, params: &mut ParamValues) {
    for def in schema.defs() {
        let ParamType::FilePath {
            save: true,
            extensions,
        } = &def.ty
        else {
            continue;
        };
        let Some(first) = extensions.first() else {
            continue;
        };
        if let Some(Value::Path(path)) = params.get_mut(&def.name)
            && path.extension().is_none()
        {
            *path = path.with_extension(first);
        }
    }
}

/// The value that `edit` makes of `current`.
///
/// A coordinate edit replaces one coordinate, in millimetres, of the current point. An angle edit
/// replaces one angle, in radians, of the current rotation. A point or rotation that is not set
/// yet starts at zero.
pub(crate) fn edited(current: &FieldValue, edit: &ParamEdit) -> Value {
    let triple = match current {
        FieldValue::Single(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
        _ => DVec3::ZERO,
    };
    let with = |axis: usize, component: f64| {
        let mut vector = triple;
        vector[axis] = component;
        vector
    };
    match edit {
        ParamEdit::Set(value) => value.clone(),
        ParamEdit::PointX(x) => Value::Point3(with(0, *x)),
        ParamEdit::PointY(y) => Value::Point3(with(1, *y)),
        ParamEdit::PointZ(z) => Value::Point3(with(2, *z)),
        ParamEdit::AngleX(x) => Value::Rotation(with(0, *x)),
        ParamEdit::AngleY(y) => Value::Rotation(with(1, *y)),
        ParamEdit::AngleZ(z) => Value::Rotation(with(2, *z)),
    }
}

/// Ties the editor `response` of the parameter `def` to its visible label `label`: names the
/// editor after the label, as a screen reader reads a row, and shows the setting's help on
/// hover over either. The fields of a point or rotation keep their own axis names.
pub(crate) fn attach_label(response: &Response, label: &Response, name: &str, def: &ParamDef) {
    if !names_its_axes(&def.ty) {
        response.clone().labelled_by(label.id).accessible_name(name);
    }
    with_help(response.clone(), &def.help);
    with_help(label.clone(), &def.help);
}

/// Whether a parameter of type `ty` is drawn as a text-style field, the only kind that gives up
/// the keyboard focus on Enter. A prompt gives its initial focus only to such a field, so Enter
/// can still run it.
fn takes_text(ty: &ParamType) -> bool {
    matches!(
        ty,
        ParamType::Text { .. }
            | ParamType::Number { .. }
            | ParamType::Int { .. }
            | ParamType::Point3
            | ParamType::Rotation
            | ParamType::FilePath { .. }
    )
}

/// Selects the whole of `text` in the text field `field`.
pub(crate) fn select_all(ctx: &Context, field: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, field) {
        let ends = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
        state.cursor.set_char_range(Some(ends));
        state.store(ctx, field);
    }
}

/// What a prompt reads besides the command: the texts, the pickers and the session.
#[derive(Clone, Copy)]
pub(crate) struct PromptEnv<'a> {
    /// The texts of the interface.
    pub(crate) strings: &'a Strings,
    /// The system file pickers, when the program has them.
    pub(crate) dialogs: Option<&'a dyn FileDialogs>,
    /// The session, which names the project a save picker suggests a file name from.
    pub(crate) session: &'a Session,
}

/// What the user decided in one frame of a prompt.
#[derive(Debug, PartialEq)]
pub(crate) enum PromptAnswer {
    /// The prompt stays open.
    Open,
    /// The user closed the prompt without running the command.
    Cancel,
    /// The user asked to run the command with these parameters, which pass the schema.
    Run(ParamValues),
}

/// The prompt that asks for the parameters of one command.
pub(crate) struct ParamPrompt {
    /// The command the prompt runs.
    command: CommandId,
    /// The settings the prompt asks for.
    schema: ParamSchema,
    /// The settings the command gets besides the asked ones.
    fixed: ParamValues,
    /// For an asked choice, the value each option id stands for.
    stand_for: BTreeMap<ParamName, BTreeMap<String, Value>>,
    /// The window's title: the command's name.
    title: String,
    /// What is shown above the fields, about the command and the project as they are.
    pub(crate) note: Option<String>,
    /// The value of each parameter, in schema order. A required parameter starts missing.
    values: Vec<FieldValue>,
    /// What stops the command running, shown inside the prompt.
    problem: Option<String>,
    /// Whether the first field still has to take the keyboard focus.
    focus_first: bool,
    /// The picker opened by a browse button, with the index of the path parameter it fills.
    browsing: Option<(usize, PendingPick)>,
}

impl ParamPrompt {
    /// A prompt for `def`, titled `title`. Every parameter starts from its default, or missing
    /// when it has none.
    pub(crate) fn new(def: &CommandDef, title: String) -> ParamPrompt {
        ParamPrompt::over(
            def.id.clone(),
            title,
            def.params.clone(),
            ParamValues::new(),
        )
    }

    /// A prompt that asks only for `fields`, each starting from its default, and runs
    /// `command` with them and `fixed`.
    pub(crate) fn asking(
        command: CommandId,
        title: String,
        fields: Vec<Field>,
        fixed: ParamValues,
    ) -> ParamPrompt {
        let mut defs = Vec::new();
        let mut stand_for = BTreeMap::new();
        for (def, options) in fields {
            if !options.is_empty() {
                stand_for.insert(def.name.clone(), options.into_iter().collect());
            }
            defs.push(def);
        }
        let schema = ParamSchema::new(defs).expect("the asked settings of a built-in command");
        let mut prompt = ParamPrompt::over(command, title, schema, fixed);
        prompt.stand_for = stand_for;
        prompt
    }

    fn over(
        command: CommandId,
        title: String,
        schema: ParamSchema,
        fixed: ParamValues,
    ) -> ParamPrompt {
        let start = |param: &ParamDef| {
            let default = param.default.clone();
            default.map_or(FieldValue::Missing, FieldValue::Single)
        };
        let values = schema.defs().iter().map(start).collect();
        ParamPrompt {
            command,
            schema,
            fixed,
            stand_for: BTreeMap::new(),
            title,
            note: None,
            values,
            problem: None,
            focus_first: true,
            browsing: None,
        }
    }

    /// The command the prompt runs.
    pub(crate) fn command(&self) -> &CommandId {
        &self.command
    }

    /// The parameters the user gave, or the reason the command cannot run with them.
    ///
    /// A required parameter that is still missing is named first. Then a path to write gets its
    /// extension, and last the schema checks every value.
    fn collect(&self, strings: &Strings) -> Result<ParamValues, String> {
        let mut params = ParamValues::new();
        for (param, value) in self.schema.defs().iter().zip(&self.values) {
            match value {
                FieldValue::Single(value) => {
                    params.insert(param.name.clone(), value.clone());
                }
                _ if param.default.is_none() => {
                    let args = [("param", param.label.as_str())];
                    return Err(strings.format(PromptText::Missing, &args));
                }
                _ => {}
            }
        }
        add_save_extensions(&self.schema, &mut params);
        if let Err(error) = self.schema.resolve(&params) {
            return Err(error.to_string());
        }
        for (name, options) in &self.stand_for {
            if let Some(Value::Choice(id)) = params.get(name)
                && let Some(value) = options.get(id)
            {
                params.insert(name.clone(), value.clone());
            }
        }
        params.extend(self.fixed.clone());
        Ok(params)
    }

    /// Draws the prompt as a modal window over `ctx` and returns what the user decided.
    ///
    /// One row per parameter, in schema order. A path row has a browse button when the program
    /// has file pickers. The first text-style parameter takes the keyboard focus when the prompt
    /// opens. Enter runs only when no widget has the focus, and a text-style field gives up its
    /// focus on Enter, so Enter in one runs too; a focused button, checkbox or choice keeps the
    /// Enter. Escape cancels. Neither acts while a multi-line text field has the focus. A click
    /// outside the window does nothing. Run first takes in the edit in progress, which an editor
    /// commits when it loses the focus, then names a required value still missing or the
    /// schema's refusal inside the prompt, which then stays open.
    pub(crate) fn show(&mut self, ctx: &Context, env: &PromptEnv<'_>) -> PromptAnswer {
        let editor = EditorEnv {
            strings: env.strings,
            enabled: true,
        };
        let mut edits: Vec<(usize, ParamChange)> = Vec::new();
        let mut multiline_focus = false;
        let (mut run, mut cancel) = (false, false);
        let mut focus_wanted = self.focus_first;
        let modal = egui::Modal::new(egui::Id::unique(PROMPT_ID)).show(ctx, |ui| {
            ui.heading(&self.title);
            if let Some(note) = &self.note {
                ui.label(note);
            }
            for (index, param) in self.schema.defs().iter().enumerate() {
                let name = &param.label;
                let label = ui.label(name);
                let colour = param.name.as_str() == "colour";
                let (change, response) = ui
                    .horizontal(|ui| {
                        let value = &self.values[index];
                        let shown = if colour {
                            colour_picker(ui, name, value, &editor)
                        } else {
                            show_field(ui, param, value, &editor)
                        };
                        if matches!(param.ty, ParamType::FilePath { .. })
                            && let Some(dialogs) = env.dialogs
                        {
                            let idle = self.browsing.is_none();
                            let browse = egui::Button::new(env.strings.text(PromptText::Browse));
                            if ui.add_enabled(idle, browse).clicked() {
                                let pick = start_pick(
                                    dialogs,
                                    &self.title,
                                    &param.ty,
                                    env.strings,
                                    env.session,
                                    None,
                                );
                                self.browsing = pick.map(|pick| (index, pick));
                            }
                        }
                        shown
                    })
                    .inner;
                attach_label(&response, &label, name, param);
                // The colour picker's response is its "Automatic" choice, which Enter would click.
                if focus_wanted && takes_text(&param.ty) && !colour {
                    response.request_focus();
                    focus_wanted = false;
                    // Typing into a field that starts with a text replaces the text.
                    if let FieldValue::Single(Value::Text(text)) = &self.values[index] {
                        select_all(ui.ctx(), response.id, text);
                    }
                }
                let multiline = matches!(
                    param.ty,
                    ParamType::Text {
                        multiline: true,
                        ..
                    }
                );
                multiline_focus |= multiline && holds_focus(&response);
                edits.extend(change.map(|change| (index, change)));
            }
            if let Some(problem) = &self.problem {
                let colour = ui.visuals().error_fg_color;
                ui.label(egui::RichText::new(problem).color(colour));
            }
            ui.horizontal(|ui| {
                run = ui.button(env.strings.text(PromptText::Run)).clicked();
                cancel = ui.button(env.strings.text(PromptText::Cancel)).clicked();
            });
        });
        let closed = modal.should_close() && !modal.backdrop_response.clicked();
        let enter = ctx.input(|input| input.key_pressed(egui::Key::Enter))
            && ctx.memory(|memory| memory.focused().is_none());
        self.focus_first = false;
        for (index, change) in edits {
            let value = edited(&self.values[index], &change.edit);
            self.values[index] = FieldValue::Single(value);
        }
        if let Some((index, pick)) = self.browsing.take() {
            match pick.poll() {
                Poll::Pending => {
                    self.browsing = Some((index, pick));
                    ctx.request_repaint_after(PICK_POLL);
                }
                Poll::Ready(Some(path)) => {
                    self.values[index] = FieldValue::Single(Value::Path(path));
                }
                Poll::Ready(None) => {}
            }
        }
        if cancel || (closed && !multiline_focus) {
            return PromptAnswer::Cancel;
        }
        if !(run || (enter && !multiline_focus)) {
            return PromptAnswer::Open;
        }
        match self.collect(env.strings) {
            Ok(params) => PromptAnswer::Run(params),
            Err(problem) => {
                self.problem = Some(problem);
                PromptAnswer::Open
            }
        }
    }
}
