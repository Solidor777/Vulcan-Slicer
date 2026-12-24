// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that read and write files: the project file, STL import and export, and the
//! recovery of a crashed run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glam::DVec3;
use vulcan_geom::{Box3, MeshHash, weld};
use vulcan_graph::built_in_name as name;
use vulcan_graph::eval::visible;
use vulcan_graph::project::{self, LoadWarning, Snapshot, ViewState};
use vulcan_graph::scene::{self, GROUP, IMPORT, MODEL, PLACE, PLATE};
use vulcan_graph::{
    Catalog, Editor, History, KindId, ObjectId, ParamDef, ParamSchema, ParamType, ParamValues,
    Value,
};
use vulcan_io::{MeshIoError, MeshStore, read_stl, write_stl};
use vulcan_task::{Queue, TaskContext};

use crate::command::plain;
use crate::steps::StepMod;
use crate::{
    CommandContext, CommandDef, CommandError, CommandId, JobFinish, JobKind, JobStart, JobWork,
    KeyChord, Mod, Registrar, RegistryError, Selection, Session,
};

/// The id of the command that saves to the project's own file.
pub(crate) const SAVE: &str = "file.save";
/// The id of the command that saves to a chosen file.
pub(crate) const SAVE_AS: &str = "file.save_as";
pub(crate) const REPLACE_FILE: &str = "step.replace_file";

/// The space between two models of an import, in millimetres.
const GAP_MM: f64 = 5.0;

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

/// A project that holds one plate and counts as saved.
pub(crate) fn new_editor(catalog: &Arc<Catalog>) -> Editor {
    let document = scene::new_document(catalog);
    Editor::from_parts(document, History::default(), Arc::clone(catalog))
}

/// Registers the `file` commands.
pub(crate) struct FileMod {
    /// The crashed runs.
    pub(crate) runs: SharedRuns,
}

impl Mod for FileMod {
    fn namespace(&self) -> &str {
        "file"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let discard = || {
            def(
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
            command("file.new", "New", new_project)
                .with_shortcut(chord("Mod+N"))
                .with_params(schema(vec![discard()])),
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
            job("file.import_stl", "Import STL", import)
                .with_shortcut(chord("Mod+I"))
                .with_params(schema(vec![def(
                    "paths",
                    "Files",
                    ParamType::List {
                        item: Box::new(ParamType::FilePath {
                            save: false,
                            extensions: vec!["stl".to_owned()],
                        }),
                        min_len: 0,
                        max_len: usize::MAX,
                    },
                    None,
                    "A list of STL files.",
                )])),
            job("file.export_stl", "Export STL", export)
                .with_shortcut(chord("Mod+E"))
                .with_params(schema(vec![
                    ParamDef {
                        help: overwritten.to_owned(),
                        ..path_def("path", true, &["stl"], None)
                    },
                    def(
                        "models",
                        "Models",
                        ParamType::RefList { kinds: Vec::new() },
                        Some(Value::RefList(Default::default())),
                        "Empty for the selected models, or all visible ones.",
                    ),
                    def(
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
            def(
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
            CommandDef::job(id("file.recover"), "Recover", move |start, params| {
                recover(&runs, start, params)
            })
            .with_params(schema(vec![run(), discard()]))
            .internal(),
        )?;
        let runs = Arc::clone(&self.runs);
        registrar.command(
            CommandDef::new(
                id("file.discard_recovery"),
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

/// The `step` commands with the one that replaces the file of an Import.
pub(crate) struct StepFilesMod;

impl Mod for StepFilesMod {
    fn namespace(&self) -> &str {
        StepMod.namespace()
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        StepMod.register(registrar)?;
        let step = def(
            "step",
            "Step",
            ParamType::Ref {
                kinds: Vec::new(),
                optional: true,
            },
            Some(Value::Ref(None)),
            "The Import step; empty for the selected one.",
        );
        registrar.command(
            job(REPLACE_FILE, "Replace file", replace_file)
                .with_params(schema(vec![step, path_def("path", false, &["stl"], None)])),
        )
    }
}

fn id(text: &str) -> CommandId {
    CommandId::parse(text).expect("a built-in command id is valid")
}

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).expect("a built-in shortcut is valid")
}

fn kind(text: &str) -> KindId {
    KindId::parse(text).expect("a built-in kind id is valid")
}

fn command(
    command: &str,
    label: &str,
    run: fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError>,
) -> CommandDef {
    CommandDef::new(id(command), label, run)
}

fn job(
    command: &str,
    label: &str,
    start: fn(&JobStart<'_>, &ParamValues) -> Result<JobWork, CommandError>,
) -> CommandDef {
    CommandDef::job(id(command), label, start)
}

fn def(id: &str, label: &str, ty: ParamType, default: Option<Value>, help: &str) -> ParamDef {
    ParamDef {
        name: name(id),
        label: label.to_owned(),
        help: help.to_owned(),
        ty,
        default,
    }
}

fn path_def(id: &str, save: bool, extensions: &[&str], default: Option<Value>) -> ParamDef {
    let ty = ParamType::FilePath {
        save,
        extensions: extensions.iter().map(|text| (*text).to_owned()).collect(),
    };
    def(id, "File", ty, default, "The file.")
}

fn schema(defs: Vec<ParamDef>) -> ParamSchema {
    ParamSchema::new(defs)
        .expect("a built-in command schema is valid")
        .grouped_as_options()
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

/// The file's name as a person reads it.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// A share of the work done, for a reader or writer that stops when the task is cancelled.
fn watch(context: &TaskContext) -> impl FnMut(f32) -> bool {
    |share| {
        context.set_progress(share);
        context.check().is_ok()
    }
}

fn new_project(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    may_replace(context.session(), given_up(context.session(), params))?;
    let editor = new_editor(context.session().registry().catalog());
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
                project::open(&path, &catalog, &meshes, &mut watch(task)).map_err(failure)?;
            let finish: JobFinish = Box::new(move |context| {
                may_replace(context.session(), given_up)?;
                let Snapshot {
                    document,
                    history,
                    view,
                } = loaded.snapshot;
                let editor = Editor::from_parts(document, history, catalog);
                context.set_project(editor, Some(path), view, loaded.warnings);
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

/// A mesh read from an STL file.
struct ReadMesh {
    file_name: String,
    hash: MeshHash,
    bounds: Box3,
    left_out: usize,
}

impl ReadMesh {
    /// Reads the file, joins its equal corners and hands the mesh to `meshes`.
    fn from(
        path: &Path,
        meshes: &MeshStore,
        task: &TaskContext,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> Result<ReadMesh, CommandError> {
        let soup = read_stl(path, step).map_err(failure)?;
        let joined =
            weld::join_equal_corners(&soup, task).map_err(|_| failure(MeshIoError::Stopped))?;
        let file_name = file_name(path);
        let Some(bounds) = joined.mesh.bounds().filter(|_| !joined.mesh.is_empty()) else {
            return Err(failure(MeshIoError::NoTriangles { file: file_name }));
        };
        let hash = joined.mesh.hash();
        meshes.add(hash, Arc::new(joined.mesh));
        Ok(ReadMesh {
            file_name,
            hash,
            bounds,
            left_out: joined.left_out,
        })
    }

    /// The settings of an Import step that name this mesh.
    fn settings(&self) -> ParamValues {
        ParamValues::from([
            (name("file_name"), Value::Text(self.file_name.clone())),
            (name("mesh"), Value::Mesh(self.hash)),
            (name("left_out"), Value::Int(self.left_out as i64)),
        ])
    }
}

/// The files a run names.
fn paths(value: Option<&Value>) -> Option<Vec<PathBuf>> {
    let Value::List(items) = value? else {
        return None;
    };
    items
        .iter()
        .map(|item| match item {
            Value::Path(path) => Some(path.clone()),
            _ => None,
        })
        .collect()
}

fn import(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let paths = paths(params.get(&name("paths")))
        .filter(|paths| !paths.is_empty())
        .ok_or_else(|| refusal("Choose at least one STL file."))?;
    let meshes = Arc::clone(start.meshes);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: paths.iter().map(|path| file_name(path)).collect(),
        work: Box::new(move |progress, task| {
            let mut read = Vec::new();
            for (index, path) in paths.iter().enumerate() {
                let mut step = |share| {
                    progress.part(index, share);
                    task.check().is_ok()
                };
                match ReadMesh::from(path, &meshes, task, &mut step) {
                    Ok(mesh) => read.push(mesh),
                    Err(error) => progress.fail_part(index, error.message()),
                }
                progress.part(index, 1.0);
            }
            if read.is_empty() {
                return Err(refusal("None of the files could be read."));
            }
            let finish: JobFinish = Box::new(move |context| add_models(context, &read));
            Ok(finish)
        }),
    })
}

/// Adds a model for each mesh, in a row along x on the plate's surface: centred on an empty plate,
/// else to the right of what is there.
fn add_models(context: &mut CommandContext<'_>, read: &[ReadMesh]) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let (plate, size) = document
        .objects_of_kind(&kind(PLATE))
        .next()
        .and_then(|plate| match plate.value(&name("size")) {
            Some(Value::Point3(size)) => Some((plate.id(), *size)),
            _ => None,
        })
        .ok_or_else(|| refusal("The project has no plate."))?;
    let there = document
        .objects_of_kind(&kind(MODEL))
        .filter(|model| model.value(&name("plate")) == Some(&Value::Ref(Some(plate))))
        .filter_map(|model| context.shapes().world_box(model.id()))
        .reduce(Box3::union);
    let row: f64 = read.iter().map(|mesh| mesh.bounds.size().x).sum::<f64>()
        + GAP_MM * (read.len() - 1) as f64;
    let mut left = there.map_or((size.x - row) / 2.0, |there| there.max.x + GAP_MM);
    let models = context.edit(|edit| {
        let mut models = Vec::new();
        for mesh in read {
            let centre = mesh.bounds.centre();
            let shift = DVec3::new(
                left - mesh.bounds.min.x,
                size.y / 2.0 - centre.y,
                -mesh.bounds.min.z,
            );
            left += mesh.bounds.size().x + GAP_MM;
            let mut settings = mesh.settings();
            settings.insert(name("reference_point"), Value::Point3(centre));
            let import = edit.insert(&kind(IMPORT), settings)?;
            let place = ParamValues::from([
                (name("input"), Value::Ref(Some(import))),
                (name("move"), Value::Point3(shift)),
                (name("pivot"), Value::Point3(centre)),
            ]);
            let place = edit.insert(&kind(PLACE), place)?;
            let title = Path::new(&mesh.file_name)
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
            let model = ParamValues::from([
                (name("name"), Value::Text(title)),
                (name("plate"), Value::Ref(Some(plate))),
                (name("last"), Value::Ref(Some(place))),
            ]);
            models.push(edit.insert(&kind(MODEL), model)?);
        }
        Ok(models)
    })?;
    context.set_selection(Selection::from_ids(models));
    Ok(())
}

fn replace_file(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let document = start.session.editor().document();
    let step = match params.get(&name("step")) {
        Some(&Value::Ref(Some(step))) => Some(step),
        _ => start.session.selected_step(),
    }
    .filter(|&step| {
        document
            .object(step)
            .is_some_and(|object| *object.kind() == kind(IMPORT))
    })
    .ok_or_else(|| refusal("Only an Import step has a file to replace."))?;
    let path = path(params);
    let meshes = Arc::clone(start.meshes);
    let old = match document
        .object(step)
        .and_then(|object| object.value(&name("mesh")))
    {
        Some(&Value::Mesh(hash)) => Some(hash),
        _ => None,
    };
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            // Asked before the file is read, which may bring this very mesh.
            let was_missing = old.is_some_and(|hash| !meshes.has(hash));
            let mesh = ReadMesh::from(&path, &meshes, task, &mut watch(task))?;
            let finish: JobFinish = Box::new(move |context| {
                context.edit(|edit| {
                    for (setting, value) in mesh.settings() {
                        edit.set(step, &setting, value)?;
                    }
                    Ok(())
                })?;
                // The project file lacks the mesh, also when no setting has changed.
                if was_missing {
                    context.editor_mut().mark_unsaved();
                }
                Ok(())
            });
            Ok(finish)
        }),
    })
}

/// The models an export writes: those named, a group standing for its contents; with none named,
/// the selected ones; with none selected, all visible ones.
fn exported(session: &Session, params: &ParamValues) -> Vec<ObjectId> {
    let document = session.editor().document();
    let is = |id: ObjectId, wanted: &str| {
        document
            .object(id)
            .is_some_and(|object| *object.kind() == kind(wanted))
    };
    let mut waiting: Vec<ObjectId> = match params.get(&name("models")) {
        Some(Value::RefList(models)) => models.to_vec(),
        _ => Vec::new(),
    };
    if waiting.is_empty() {
        waiting = session.selection().ids().to_vec();
    }
    if waiting.is_empty() {
        return document
            .objects_of_kind(&kind(MODEL))
            .map(|model| model.id())
            .filter(|&model| visible(document, model))
            .collect();
    }
    let mut models = Vec::new();
    waiting.reverse();
    while let Some(node) = waiting.pop() {
        if is(node, GROUP) {
            waiting.extend(scene::members(document, Some(node)));
        } else if !models.contains(&node) {
            models.push(node);
        }
    }
    models
}

fn export(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let step = match params.get(&name("step")) {
        Some(&Value::Ref(step)) => step,
        _ => None,
    };
    let models = exported(start.session, params);
    let document = start.session.editor().document();
    let is_model = |id: ObjectId| {
        document
            .object(id)
            .is_some_and(|object| *object.kind() == kind(MODEL))
    };
    if !models.iter().all(|&model| is_model(model)) {
        return Err(refusal("Only models and groups can be exported."));
    }
    if let Some(step) = step
        && !matches!(&models[..], [only] if scene::steps_of(document, *only).contains(&step))
    {
        return Err(refusal(
            "A step can be exported only with the one model it belongs to.",
        ));
    }
    let mut bodies = Vec::new();
    for model in models {
        let made = start
            .shapes
            .bodies(model, step)
            .map_err(CommandError::Failed)?;
        bodies.extend(
            made.bodies
                .iter()
                .map(|body| (Arc::clone(&body.mesh), body.placement)),
        );
    }
    if bodies.is_empty() {
        return Err(refusal("There is nothing to export."));
    }
    let path = path(params);
    Ok(JobWork {
        kind: JobKind::Export,
        queue: Queue::Background,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            write_stl(&path, &bodies, &mut watch(task)).map_err(failure)?;
            let finish: JobFinish = Box::new(|_| Ok(()));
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
            meshes.write_waiting().map_err(failure)?;
            let finish: JobFinish = Box::new(move |context| {
                may_replace(context.session(), given_up)?;
                let mut editor = Editor::from_parts(document, history, catalog);
                editor.mark_unsaved();
                context.set_project(editor, original, view, warnings);
                let mut runs = lock(&runs);
                runs.offered.remove(&run);
                runs.recovered.push(run);
                Ok(())
            });
            Ok(finish)
        }),
    })
}
