// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that read and write files: the project file, import and export of models, and the
//! recovery of a crashed run.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::session::Request;
use vulcan_graph::built_in_name as name;
use vulcan_graph::project::{self, LoadWarning, ProjectError, Snapshot, ViewState};
use vulcan_graph::{
    Catalog, ChoiceOption, Editor, History, KindId, Message, ParamDef, ParamType, ParamValues,
    QualifiedName, Value,
};
use vulcan_io::{Format, MeshIoError, MeshStore};
use vulcan_profile::Library;
use vulcan_task::{Queue, TaskContext};

use crate::command::{command_id, plain, schema, setting};
use crate::plate;
use crate::profiles::{self, SharedLibrary};
use crate::steps::{StepMod, items};
use crate::{
    CommandContext, CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, KeyChord,
    MessageDef, Mod, Registrar, RegistryError, Session,
};

mod export;
mod import;
#[cfg(test)]
mod tests;

/// The id of the command that makes a new project.
const NEW: &str = "file.new";
/// The id of the command that saves to the project's own file.
pub(crate) const SAVE: &str = "file.save";
/// The id of the command that saves to a chosen file.
pub(crate) const SAVE_AS: &str = "file.save_as";
pub(crate) const REPLACE_FILE: &str = "step.replace_file";
/// The message that says why there is no file to replace.
const NOT_AN_IMPORT: &str = "step.not_an_import";
/// The sentence of [`NOT_AN_IMPORT`].
const NOT_AN_IMPORT_TEXT: &str = "Only an Import step has a file to replace.";

/// The units a file that states none can be read in: the id and label of the choice, and the
/// millimetres in one.
const UNITS: [(&str, &str, f32); 3] = [
    ("mm", "Millimetres", 1.0),
    ("cm", "Centimetres", 10.0),
    ("inch", "Inches", 25.4),
];

/// Where the project of a crashed run is.
#[derive(Clone)]
pub(crate) struct Offered {
    /// The folder of its recovery copy.
    pub(crate) copy: PathBuf,
    /// The folder of its meshes.
    pub(crate) meshes: PathBuf,
    /// The file it was saved in, if it was.
    pub(crate) original: Option<PathBuf>,
}

/// The crashed runs, as the recovery commands see them.
#[derive(Default)]
pub(crate) struct Runs {
    /// The runs still offered, by name.
    pub(crate) offered: BTreeMap<String, Offered>,
    /// The runs whose folder is to go at once.
    pub(crate) discarded: Vec<String>,
    /// The runs whose folder is to go once this run holds their project.
    pub(crate) recovered: Vec<String>,
}

/// The runs, shared by the commands and the engine.
pub(crate) type SharedRuns = Arc<Mutex<Runs>>;

/// The runs, also after a thread stopped on a fault while it held them.
pub(crate) fn lock(runs: &SharedRuns) -> MutexGuard<'_, Runs> {
    runs.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A project that holds one plate and counts as saved. The plate has the printer picked last, when
/// there is one that a plate can take, and with it the resin picked last, when that is for the
/// printer.
pub(crate) fn new_editor(catalog: &Arc<Catalog>, library: &Library) -> Editor {
    let machine = library
        .picked_machine()
        .filter(|machine| plate::lacking(machine).is_none());
    let fresh = |document| Editor::from_parts(document, History::default(), Arc::clone(catalog));
    let mut editor = fresh(vulcan_ops::new_project(catalog, machine));
    let resin = library.picked_resin().filter(|resin| {
        machine.is_some_and(|machine| plate::printer_other_than(resin, &machine.name).is_none())
    });
    let Some(resin) = resin else {
        return editor;
    };
    let at = plate::first_plate(editor.document());
    let label = Message::new(command_id(NEW).name().clone());
    editor
        .edit(&label, None, |edit| plate::pick(edit, at, &resin))
        .expect("a resin of the library fits a new plate");
    // The resin is part of what a new project holds, not a change to it.
    fresh(editor.document().clone())
}

/// Registers the `file` commands.
pub(crate) struct FileMod {
    /// The crashed runs.
    pub(crate) runs: SharedRuns,
    /// The saved profiles, which name the machine of a new project.
    pub(crate) library: SharedLibrary,
}

impl Mod for FileMod {
    fn namespace(&self) -> &str {
        "file"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let discard = || {
            setting(
                "discard",
                "Discard changes",
                ParamType::Bool,
                Some(Value::Bool(false)),
                "Whether unsaved changes may be lost.",
            )
        };
        let project = |save| path_def("path", save, &["vulcan"], None);
        let overwritten = "The file. An existing file is overwritten.";
        let commands = [
            {
                let library = Arc::clone(&self.library);
                CommandDef::new(command_id(NEW), "New", move |context, params| {
                    new_project(context, &library, params)
                })
                .with_shortcut(chord("Mod+N"))
                .with_params(schema(vec![discard()]))
            },
            job("file.open", "Open", open)
                .with_shortcut(chord("Mod+O"))
                .with_params(schema(vec![project(false), discard()])),
            job(SAVE, "Save", save)
                .with_shortcut(chord("Mod+S"))
                .with_params(schema(vec![path_def(
                    "path",
                    true,
                    &["vulcan"],
                    Some(Value::Path(PathBuf::new())),
                )])),
            job(SAVE_AS, "Save as", save)
                .with_shortcut(chord("Mod+Shift+S"))
                .with_params(schema(vec![ParamDef {
                    help: overwritten.to_owned(),
                    ..project(true)
                }])),
            job("file.import", "Import", import::import)
                .with_shortcut(chord("Mod+I"))
                .with_params(schema(vec![
                    setting(
                        "paths",
                        "Files",
                        ParamType::List {
                            item: Box::new(ParamType::FilePath {
                                save: false,
                                extensions: model_extensions(),
                            }),
                            min_len: 0,
                            max_len: usize::MAX,
                        },
                        None,
                        "A list of model files.",
                    ),
                    unit_setting(),
                ])),
            job("file.export", "Export", export::export)
                .with_shortcut(chord("Mod+E"))
                .with_params(schema(vec![
                    ParamDef {
                        help: overwritten.to_owned(),
                        ..model_path(true)
                    },
                    setting(
                        "models",
                        "Models",
                        ParamType::RefList { kinds: Vec::new() },
                        Some(Value::RefList(Default::default())),
                        "Empty for the selected models, or all visible ones.",
                    ),
                    setting(
                        "step",
                        "Step",
                        ParamType::Ref {
                            kinds: Vec::new(),
                            optional: true,
                        },
                        Some(Value::Ref(None)),
                        "The step whose result is written; none for the last one.",
                    ),
                ])),
        ];
        for command in commands {
            registrar.command(command)?;
        }
        let run = || {
            setting(
                "run",
                "Recovery copy",
                ParamType::Text {
                    multiline: false,
                    max_chars: 255,
                },
                None,
                "The name of the crashed run.",
            )
        };
        let runs = Arc::clone(&self.runs);
        registrar.command(
            CommandDef::job(
                command_id("file.recover"),
                "Recover",
                move |start, params| recover(&runs, start, params),
            )
            .with_params(schema(vec![run(), discard()]))
            .internal(),
        )?;
        let runs = Arc::clone(&self.runs);
        registrar.command(
            CommandDef::new(
                command_id("file.discard_recovery"),
                "Discard recovery copy",
                move |_context, params| {
                    let run = text(params, "run");
                    let mut runs = lock(&runs);
                    if runs.offered.remove(&run).is_none() {
                        return Err(no_run(&run));
                    }
                    runs.discarded.push(run);
                    Ok(())
                },
            )
            .with_params(schema(vec![run()]))
            .internal(),
        )
    }
}

/// The `step` commands, with those on items and the one that replaces the file of an Import.
pub(crate) struct StepFilesMod {
    /// The saved profiles, which hold the support types a new rule can bring.
    pub(crate) library: SharedLibrary,
}

impl Mod for StepFilesMod {
    fn namespace(&self) -> &str {
        StepMod.namespace()
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        StepMod.register(registrar)?;
        items::register(registrar, &self.library)?;
        let step = setting(
            "step",
            "Step",
            ParamType::Ref {
                kinds: Vec::new(),
                optional: true,
            },
            Some(Value::Ref(None)),
            "The Import step; empty for the selected one.",
        );
        let reason = QualifiedName::parse(NOT_AN_IMPORT).expect("a built-in message key is valid");
        registrar.message(MessageDef::new(reason.clone(), NOT_AN_IMPORT_TEXT))?;
        registrar.command(
            job(REPLACE_FILE, "Replace file", import::replace_file)
                .with_params(schema(vec![step, model_path(false), unit_setting()]))
                .with_enabled_because(
                    |session, params| import::replaced_step(session, params).is_some(),
                    reason,
                ),
        )
    }
}

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).expect("a built-in shortcut is valid")
}

fn kind(text: &str) -> KindId {
    KindId::parse(text).expect("a built-in kind id is valid")
}

fn job(
    command: &str,
    label: &str,
    start: fn(&JobStart<'_>, &ParamValues) -> Result<JobWork, CommandError>,
) -> CommandDef {
    CommandDef::job(command_id(command), label, start)
}

fn path_def(id: &str, save: bool, extensions: &[&str], default: Option<Value>) -> ParamDef {
    let ty = ParamType::FilePath {
        save,
        extensions: extensions.iter().map(|text| (*text).to_owned()).collect(),
    };
    setting(id, "File", ty, default, "The file.")
}

/// The file endings of every format of a model file.
fn model_extensions() -> Vec<String> {
    Format::ALL
        .iter()
        .flat_map(|format| format.extensions())
        .map(|extension| (*extension).to_owned())
        .collect()
}

/// The setting that names one model file.
fn model_path(save: bool) -> ParamDef {
    let ty = ParamType::FilePath {
        save,
        extensions: model_extensions(),
    };
    setting("path", "File", ty, None, "The file.")
}

/// The setting that says what unit the files are in that state none.
fn unit_setting() -> ParamDef {
    let options = UNITS
        .iter()
        .map(|&(id, label, _)| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .collect();
    let default = Value::Choice(UNITS[0].0.to_owned());
    setting(
        "unit",
        "Unit",
        ParamType::Choice { options },
        Some(default),
        "The unit of a file that states none.",
    )
}

/// The millimetres in the unit the run names, one when it names none.
fn unit_mm(params: &ParamValues) -> f32 {
    let Some(Value::Choice(chosen)) = params.get(&name("unit")) else {
        return 1.0;
    };
    UNITS
        .iter()
        .find(|(id, ..)| id == chosen)
        .map_or(1.0, |&(.., mm)| mm)
}

/// The file the run names, as a full path, so that it stays the same file when the program is
/// next started from another folder. Empty when the run names none.
fn path(params: &ParamValues) -> PathBuf {
    match params.get(&name("path")) {
        // Only an empty path, or a lost current folder, has no full form.
        Some(Value::Path(path)) => std::path::absolute(path).unwrap_or_else(|_| path.clone()),
        _ => PathBuf::new(),
    }
}

fn text(params: &ParamValues, setting: &str) -> String {
    match params.get(&name(setting)) {
        Some(Value::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

/// The revision of the project whose unsaved changes the run may lose: the one it starts with,
/// when its `discard` setting is on. Changes made while it reads another project are not among them.
fn given_up(session: &Session, params: &ParamValues) -> Option<u64> {
    (params.get(&name("discard")) == Some(&Value::Bool(true)))
        .then(|| session.editor().document().revision())
}

fn refusal(sentence: &str) -> CommandError {
    CommandError::Failed(plain(sentence.to_owned()))
}

fn failure(error: impl std::fmt::Display) -> CommandError {
    CommandError::Failed(plain(error.to_string()))
}

/// The error for a disk that fills while a project is read into the working folder.
fn full_on_open() -> CommandError {
    refusal("Could not open: the disk is full.")
}

fn no_run(run: &str) -> CommandError {
    CommandError::Failed(plain(format!("There is no recovery copy named {run}.")))
}

/// Refuses when the project has changes and the run may not lose them.
fn may_replace(session: &Session, given_up: Option<u64>) -> Result<(), CommandError> {
    let editor = session.editor();
    if editor.is_modified() && given_up != Some(editor.document().revision()) {
        return Err(CommandError::UnsavedChanges);
    }
    Ok(())
}

/// A share of the work done, for a reader or writer that stops when the task is cancelled.
fn watch(context: &TaskContext) -> impl FnMut(f32) -> bool {
    |share| {
        context.set_progress(share);
        context.check().is_ok()
    }
}

fn new_project(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    may_replace(context.session(), given_up(context.session(), params))?;
    let catalog = context.session().registry().catalog();
    let editor = new_editor(catalog, &profiles::lock(library));
    context.set_project(editor, None, ViewState::default(), Vec::new());
    Ok(())
}

fn open(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let given_up = given_up(start.session, params);
    may_replace(start.session, given_up)?;
    let path = path(params);
    let catalog = Arc::clone(start.session.registry().catalog());
    let meshes = Arc::clone(start.meshes);
    Ok(JobWork {
        kind: JobKind::Replace,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            let loaded =
                project::open(&path, &catalog, &meshes, &mut watch(task)).map_err(|error| {
                    match error {
                        ProjectError::DiskFull => full_on_open(),
                        error => failure(error),
                    }
                })?;
            let finish: JobFinish = Box::new(move |context| {
                may_replace(context.session(), given_up)?;
                let Snapshot {
                    document,
                    history,
                    view,
                    results,
                } = loaded.snapshot;
                let editor = Editor::from_parts(document, history, catalog);
                context.set_project(editor, Some(path), view, loaded.warnings);
                context.session().request(Request::Saved(results));
                Ok(())
            });
            Ok(finish)
        }),
    })
}

/// The project as it is now.
pub(crate) fn snapshot(session: &Session) -> Snapshot {
    Snapshot {
        document: session.editor().document().clone(),
        history: session.editor().history().clone(),
        view: session.view_state().clone(),
        results: session.results().to_vec(),
    }
}

fn save(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let mut path = path(params);
    if path.as_os_str().is_empty() {
        path = start.session.path().ok_or(CommandError::NoPath)?.to_owned();
    }
    let project = snapshot(start.session);
    let meshes = Arc::clone(start.meshes);
    Ok(JobWork {
        kind: JobKind::Save,
        queue: Queue::Background,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            project::save(&path, &project, &meshes, &mut watch(task)).map_err(|error| {
                // A full disk's sentence already says what could not be done.
                if matches!(
                    error,
                    ProjectError::DiskFull | ProjectError::Mesh(MeshIoError::DiskFull)
                ) {
                    return failure(error);
                }
                let reason = error.to_string();
                CommandError::Failed(plain(format!(
                    "Could not save: {}.",
                    reason.trim_end_matches('.')
                )))
            })?;
            let finish: JobFinish = Box::new(move |context| {
                context.set_path(path);
                let editor = context.editor_mut();
                // Edits made while the file was written are not in it.
                if editor.history().current() == project.history.current()
                    && editor.document().content() == project.document.content()
                {
                    editor.mark_saved();
                } else {
                    editor.mark_unsaved();
                }
                Ok(())
            });
            Ok(finish)
        }),
    })
}

fn recover(
    runs: &SharedRuns,
    start: &JobStart<'_>,
    params: &ParamValues,
) -> Result<JobWork, CommandError> {
    let given_up = given_up(start.session, params);
    may_replace(start.session, given_up)?;
    let run = text(params, "run");
    let Offered {
        copy,
        meshes: source,
        original,
    } = lock(runs)
        .offered
        .get(&run)
        .cloned()
        .ok_or_else(|| no_run(&run))?;
    let catalog = Arc::clone(start.session.registry().catalog());
    let meshes = Arc::clone(start.meshes);
    let runs = Arc::clone(runs);
    Ok(JobWork {
        kind: JobKind::Replace,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            let loaded = project::read_small_files(&copy, &catalog).map_err(failure)?;
            let Snapshot {
                document,
                history,
                view,
                results,
            } = loaded.snapshot;
            let mut warnings = loaded.warnings;
            let source = MeshStore::new(source);
            let mut named = document.meshes();
            named.extend(history.meshes());
            for hash in named {
                task.check().map_err(|_| failure(MeshIoError::Stopped))?;
                match source.get(hash) {
                    Ok(mesh) => meshes.add(hash, mesh),
                    // The file may read at a later try, so the run stays offered.
                    Err(error @ MeshIoError::Io { .. }) => return Err(failure(error)),
                    Err(_) => warnings.push(LoadWarning::MeshMissing(hash)),
                }
            }
            meshes.write_waiting().map_err(|error| match error {
                MeshIoError::DiskFull => full_on_open(),
                error => failure(error),
            })?;
            let finish: JobFinish = Box::new(move |context| {
                may_replace(context.session(), given_up)?;
                let mut editor = Editor::from_parts(document, history, catalog);
                editor.mark_unsaved();
                context.set_project(editor, original, view, warnings);
                context.session().request(Request::Saved(results));
                let mut runs = lock(&runs);
                runs.offered.remove(&run);
                runs.recovered.push(run);
                Ok(())
            });
            Ok(finish)
        }),
    })
}
