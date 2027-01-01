// SPDX-License-Identifier: AGPL-3.0-only
//! The engine: the session with the workers, the evaluator, the jobs and the working folder that
//! one run of the program works with. It needs no window.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3};
use vulcan_geom::anchor::AnchorState;
use vulcan_geom::{Box3, Mesh, MeshHash, placed_bounds};
use vulcan_graph::eval::{
    Evaluator, MeshSource, SavedSupports, ShapeKey, StepState, default_memory_limit, visible,
};
use vulcan_graph::project::{self, LoadWarning, Snapshot, ViewState};
use vulcan_graph::scene::{self, GROUP, MODEL, PLATE};
use vulcan_graph::step::{StepType, StepTypes};
use vulcan_graph::working_folder::{self, CrashedRun, FolderError, WorkingFolder};
use vulcan_graph::{
    Bodies, BodyPart, BodyRole, Catalog, Document, EntryId, GestureId, KindId, Message, ObjectId,
    ParamName, ParamValues, Supports, Value,
};
use vulcan_io::MeshStore;
use vulcan_profile::{Kind, Library};
use vulcan_task::{Pool, PoolConfig, Queue, Task, TaskEnd};

use crate::answers::{Waiting, WorkerCall};
use crate::attached::Attachments;
use crate::balance::Balances;
use crate::camera::CameraMod;
use crate::checks::{Checks, Sources};
use crate::command::plain;
use crate::files::{self, FileMod, Runs, SharedRuns, StepFilesMod};
use crate::ghosts::HoleGhosts;
use crate::issues::IssueMod;
use crate::mesh_facts::{FactStore, MeshFacts};
use crate::objects::{ClipboardMod, EditMod, HistoryMod, ObjectMod, SelectMod};
use crate::plate::{self, PlateMod};
use crate::problems::{self, ProblemMod};
use crate::profiles::{self, ProfileMod, SharedLibrary};
use crate::session::Request;
use crate::skinned::Skins;
use crate::slice::{self, PlatePictures, SharedSlices, SliceMod, Slices};
use crate::steps::{GraphMod, register_kind, register_messages};
use crate::supports::SupportMod;
use crate::supports::ghost::Ghosts;
use crate::{
    CommandError, CommandId, Fix, JobFinish, JobId, JobKind, JobState, Jobs, Keymap, Mod, Problem,
    Registrar, Registry, RegistryError, Session, Shapes,
};

#[cfg(test)]
mod tests;

/// The shortest time between two starts of an autosave.
const AUTOSAVE_EVERY: Duration = Duration::from_secs(1);

/// The longest that closing waits for an autosave whose result is thrown away.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// The folder of the saved profiles inside the data folder.
const PROFILES_FOLDER: &str = "profiles";

/// The folder of the working folders inside the data folder.
const RUNS_FOLDER: &str = "recovery";

/// What an engine is made with.
pub struct EngineConfig {
    /// The folder of the application's own data.
    pub data: PathBuf,
    /// The workers.
    pub pool: PoolConfig,
    /// The most bytes of results held in memory; `None` for a quarter of the computer's memory,
    /// or no limit where its size cannot be read.
    pub memory_limit_bytes: Option<u64>,
    /// The mods besides the built-in ones.
    pub mods: Vec<Box<dyn Mod>>,
    /// The step types besides the built-in ones. Their kinds are registered by their mods.
    pub steps: Vec<Arc<dyn StepType>>,
    /// What draws the preview pictures of print files; `None` for plain ones.
    pub pictures: Option<Arc<dyn PlatePictures>>,
}

/// What running a command did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ran {
    /// The command finished.
    Done,
    /// The command started this job.
    Job(JobId),
}

/// Why an engine could not start, or could not close in order.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The mods do not fit together.
    #[error("{0}")]
    Registry(#[from] RegistryError),
    /// The working folder could not be used.
    #[error("{0}")]
    Folder(#[from] FolderError),
    /// The project could not be written while the engine closed. The recovery copy is kept.
    #[error("{0}")]
    Save(String),
}

/// What tells whether the recovery copy is behind the project.
#[derive(Debug, Clone, PartialEq)]
struct SaveKey {
    project: u64,
    revision: u64,
    entry: Option<EntryId>,
    path: Option<PathBuf>,
    modified: bool,
    view: ViewState,
    /// The keys and versions of the saved supports.
    results: Vec<(ShapeKey, ShapeKey)>,
}

/// An autosave on its way.
struct Saving {
    task: Task<Result<(), String>>,
    /// The recovered runs whose project this save holds, until it has discarded them.
    recovered: Arc<Mutex<Vec<CrashedRun>>>,
}

type Waker = Arc<dyn Fn() + Send + Sync>;

/// What the evaluator takes in of the session: the project, the document revision, the shown
/// steps and the templates.
type Seen = (u64, u64, BTreeMap<ObjectId, ObjectId>, BTreeSet<ObjectId>);

/// One run of the program without its window.
pub struct Engine {
    pub(crate) session: Session,
    pub(crate) evaluator: Evaluator,
    jobs: Jobs,
    pub(crate) pool: Pool,
    pub(crate) meshes: Arc<MeshStore>,
    /// The step types the evaluator runs.
    types: Arc<StepTypes>,
    /// The models that shape another one and are not printed.
    pub(crate) tools: BTreeSet<ObjectId>,
    folder: WorkingFolder,
    pub(crate) slices: SharedSlices,
    pub(crate) library: SharedLibrary,
    facts: FactStore,
    /// What the layers of the models hold, and the issues listed from it.
    pub(crate) checks: Checks,
    /// Where the weight of each plate falls.
    pub(crate) balances: Balances,
    /// The support that the pointer would make.
    pub(crate) ghosts: Ghosts,
    /// The drain hole that the pointer would drill.
    pub(crate) holes: HoleGhosts,
    /// The meshes with their skin that are drawn.
    pub(crate) skins: Skins,
    /// The places of the attachments, looked at in the background.
    attachments: Attachments,
    /// The calls that wait for work on a worker.
    pub(crate) worker_calls: Vec<WorkerCall>,
    crashed: Vec<CrashedRun>,
    runs: SharedRuns,
    /// What went wrong in the jobs of the open project, by the command that started each.
    pub(crate) job_problems: Vec<(CommandId, Option<String>, Problem)>,
    /// The key of the issue that a running job was started to mend, by its job.
    job_issues: BTreeMap<JobId, (ObjectId, String)>,
    /// The project, document revision, shown steps and templates the evaluator last took in.
    seen: Seen,
    /// Whether the finishes of jobs that change the project wait.
    held: bool,
    /// The steps and imported mesh of each model the evaluator last took in.
    models: BTreeMap<ObjectId, (Vec<ObjectId>, Option<MeshHash>)>,
    /// What the last started autosave holds.
    saved: SaveKey,
    saving: Option<Saving>,
    /// The save of the project started last: its job, its project and the file it writes.
    save_target: Option<(JobId, u64, PathBuf)>,
    last_save: Option<Instant>,
    autosave_problem: Option<Message>,
    /// The recovered runs that wait for the next autosave.
    recovered: Vec<String>,
    /// The calls that wait for a state.
    pub(crate) waits: Vec<Waiting>,
    waker: Mutex<Option<Waker>>,
    /// When the earliest timer set so far wakes.
    timer: Option<Instant>,
}

impl Engine {
    /// An engine with a new project: its registry holds the built-in commands and kinds, then
    /// those of the given mods.
    pub fn new(config: EngineConfig) -> Result<Engine, EngineError> {
        let (folder, crashed) = WorkingFolder::open(&config.data.join(RUNS_FOLDER))?;
        let runs = SharedRuns::new(Mutex::new(Runs {
            offered: crashed
                .iter()
                .map(|run| {
                    let at = files::Offered {
                        copy: run.copy_folder(),
                        meshes: run.meshes(),
                        original: run.original.clone(),
                    };
                    (run.id.clone(), at)
                })
                .collect(),
            ..Runs::default()
        }));
        let library = Arc::new(Mutex::new(Library::open(
            &config.data.join(PROFILES_FOLDER),
        )));
        let files = FileMod {
            runs: Arc::clone(&runs),
            library: Arc::clone(&library),
        };
        let profile = ProfileMod {
            library: Arc::clone(&library),
        };
        let plate = PlateMod {
            library: Arc::clone(&library),
        };
        let meshes = Arc::new(MeshStore::new(folder.meshes()));
        let slices = Slices::new(folder.slices(), Arc::clone(&meshes), config.pictures);
        let slice = SliceMod {
            slices: Arc::clone(&slices),
        };
        let support = SupportMod {
            library: Arc::clone(&library),
        };
        let step_files = StepFilesMod {
            library: Arc::clone(&library),
        };
        let built_in: [&dyn Mod; 18] = [
            &SceneMod,
            &OpsMod,
            &ObjectMod,
            &EditMod,
            &HistoryMod,
            &SelectMod,
            &ClipboardMod,
            &step_files,
            &GraphMod,
            &CameraMod,
            &files,
            &slice,
            &profile,
            &plate,
            &support,
            &crate::shape::ShapeMod,
            &ProblemMod,
            &IssueMod,
        ];
        let given = config.mods.iter().map(|given| &**given);
        let registry = Arc::new(Registry::from_mods(built_in.into_iter().chain(given))?);

        let mut types = StepTypes::new();
        vulcan_ops::register(&mut types);
        for step in config.steps {
            types.add(step);
        }
        let types = Arc::new(types);
        let pool = Pool::new(config.pool);
        let evaluator = Evaluator::new(
            pool.clone(),
            Arc::clone(&types),
            Arc::clone(&meshes),
            config
                .memory_limit_bytes
                .or_else(default_memory_limit)
                .unwrap_or(u64::MAX),
        );
        let mut session = Session::new(Arc::clone(&registry));
        let editor = files::new_editor(registry.catalog(), &profiles::lock(&library));
        session.set_project(editor, None, Default::default(), Vec::new());
        let saved = save_key(&session, &[]);
        let facts = FactStore::new(Arc::clone(&meshes));
        let mut engine = Engine {
            session,
            evaluator,
            jobs: Jobs::default(),
            pool,
            meshes,
            types,
            tools: BTreeSet::new(),
            folder,
            slices,
            library,
            facts,
            checks: Checks::default(),
            balances: Balances::default(),
            ghosts: Ghosts::default(),
            holes: HoleGhosts::default(),
            skins: Skins::default(),
            attachments: Attachments::default(),
            worker_calls: Vec::new(),
            crashed,
            runs,
            job_problems: Vec::new(),
            job_issues: BTreeMap::new(),
            seen: Seen::default(),
            held: false,
            models: BTreeMap::new(),
            saved,
            saving: None,
            save_target: None,
            last_save: None,
            autosave_problem: None,
            recovered: Vec::new(),
            waits: Vec::new(),
            waker: Mutex::new(None),
            timer: None,
        };
        engine.sync();
        Ok(engine)
    }

    /// Runs the command `command` with `settings`. Edits of runs that share a gesture join one
    /// history entry. A job command returns at once with its job, which `pump` finishes.
    pub fn run(
        &mut self,
        command: &CommandId,
        settings: &ParamValues,
        gesture: Option<GestureId>,
    ) -> Result<Ran, CommandError> {
        self.hand_over_issues(command);
        let shapes = EngineShapes {
            evaluator: &self.evaluator,
            models: &self.models,
            facts: &self.facts,
            pool: &self.pool,
            tools: &self.tools,
        };
        let mut settings = settings.clone();
        // A save that names no file goes to the file the save still under way is writing, which
        // the project takes on only when that one is done.
        let target = ParamName::new("path").expect("a built-in name is valid");
        if command.to_string() == files::SAVE
            && !settings.contains_key(&target)
            && let Some(path) = self.pending_save()
        {
            settings.insert(target.clone(), Value::Path(path));
        }
        if is_save(command) {
            self.session.set_results(self.evaluator.saved());
        }
        let work = self
            .session
            .run(command, &settings, gesture, &shapes, &self.meshes)?;
        let ran = match work {
            None => Ran::Done,
            Some(work) => {
                let about = self.issue_mended_by(command, &settings);
                let job = self.jobs.start(
                    &self.pool,
                    self.session.project(),
                    command.clone(),
                    Message::new(command.name().clone()),
                    work,
                );
                if let Some(about) = about {
                    self.job_issues.insert(job, about);
                }
                if is_save(command) {
                    let path = match settings.get(&target) {
                        Some(Value::Path(path)) if !path.as_os_str().is_empty() => {
                            Some(path.clone())
                        }
                        _ => self.session.path().map(ToOwned::to_owned),
                    };
                    self.save_target = path.map(|path| (job, self.session.project(), path));
                }
                let replaced = slice::lock(&self.slices).started(job);
                if let Some(replaced) = replaced {
                    self.jobs.cancel(replaced);
                }
                Ran::Job(job)
            }
        };
        self.changed();
        Ok(ran)
    }

    /// While `held`, the finishes of ended jobs that change the project wait, so that they do not
    /// come between the edits of a gesture; their jobs stay running and can be cancelled.
    /// [`pump`](Engine::pump) runs them, in the order their jobs ended, once they are released.
    pub fn hold_results(&mut self, held: bool) {
        self.held = held;
        if !held && self.jobs.holds_results() {
            self.wake_at(Instant::now());
        }
    }

    /// The file the last save of the open project writes, while it has not ended.
    fn pending_save(&self) -> Option<PathBuf> {
        let (id, project, path) = self.save_target.as_ref()?;
        let running = self
            .jobs
            .iter()
            .any(|job| job.id == *id && job.state == JobState::Running);
        (running && *project == self.session.project()).then(|| path.clone())
    }

    /// Finishes the ended jobs, takes in the evaluator's results, saves the recovery copy and
    /// answers the waits that are over. True when something changed.
    pub fn pump(&mut self) -> bool {
        vulcan_prof::scope!(crate::CMD, "engine.pump");
        let mut changed = false;
        for (id, project, kind, result) in self.jobs.take_ended(&self.pool, self.held) {
            changed = true;
            self.finish(id, project, kind, result);
        }
        if self.evaluator.pump() {
            changed = true;
            self.want_facts();
            self.refresh_slices();
            self.refresh_checks();
            self.follow_supports();
            self.refresh_shown();
        }
        if self.facts.take_ended() {
            changed = true;
            self.refresh_slices();
            self.refresh_checks();
        }
        changed |= slice::lock(&self.slices).poll(&self.jobs, &self.pool);
        let sources = Sources {
            document: self.session.editor().document(),
            evaluator: &self.evaluator,
            pool: &self.pool,
            meshes: &self.meshes,
        };
        changed |= self.checks.poll(&sources);
        changed |= self.balances.poll(&sources);
        changed |= self.poll_ghost();
        changed |= self.poll_hole();
        changed |= self.poll_skins();
        changed |= self.attachments.poll();
        changed |= self.forget_gone_issue();
        changed |= self.forget_mended_failures();
        changed |= self.autosave();
        self.answer_worker_calls();
        self.answer_waits();
        changed
    }

    /// Runs the finish of an ended job and records how the job fared.
    fn finish(
        &mut self,
        id: JobId,
        project: u64,
        kind: JobKind,
        result: Result<JobFinish, CommandError>,
    ) {
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let command = job.command.clone();
        let about = self.job_issues.remove(&id);
        let parts: Vec<Message> = job
            .parts
            .iter()
            .filter_map(|part| part.error.clone())
            .collect();
        // A job of a project that is no longer open changes nothing.
        let current = project == self.session.project();
        let outcome = match result {
            Ok(finish) if current => {
                let shapes = EngineShapes {
                    evaluator: &self.evaluator,
                    models: &self.models,
                    facts: &self.facts,
                    pool: &self.pool,
                    tools: &self.tools,
                };
                self.session.finish(&command, finish, &shapes)
            }
            // An edit of a project that is gone leaves nothing of the job.
            Ok(_) if matches!(kind, JobKind::Edit | JobKind::Replace) => {
                self.jobs.drop_result(id);
                return;
            }
            Ok(_) => Ok(()),
            Err(error) => Err(error),
        };
        self.changed();
        // The file may bring a mesh that steps failed for the lack of, without changing any
        // setting.
        if outcome.is_ok() && command.to_string() == files::REPLACE_FILE {
            self.evaluator.retry();
            self.facts.retry();
            let meshes = self.session.editor().document().meshes();
            if meshes.into_iter().all(|mesh| self.meshes.has(mesh)) {
                self.session.forget_missing_meshes();
            }
        }
        let mut problems = parts;
        match outcome {
            Ok(()) => {
                if current {
                    self.jobs.say(id, self.session.said());
                }
                // A command that works again ends what it left to say.
                self.job_problems.retain(|(failed, ..)| {
                    *failed != command && !(is_save(failed) && is_save(&command))
                });
            }
            Err(error) => {
                let mut why = error.message();
                // A copy that failed may hold an older state, or none.
                if is_save(&command) && self.autosave_problem.is_none() {
                    let text = self.session.registry().text(&why);
                    why = plain(format!("{text} Your work is safe in the recovery copy."));
                }
                self.jobs.fail(id, why.clone());
                problems.push(why);
            }
        }
        if current {
            // A failure to mend an issue names the model and goes with the issue.
            let model = about.as_ref().map(|&(model, _)| model);
            let key = about.map(|(_, key)| key);
            self.job_problems.extend(
                problems
                    .into_iter()
                    .map(|text| (command.clone(), key.clone(), problem(text, model, None))),
            );
        }
    }

    /// The open project.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The session's keyboard shortcuts, to change them.
    pub fn keymap_mut(&mut self) -> &mut Keymap {
        self.session.keymap_mut()
    }

    /// The results of the steps.
    pub fn evaluator(&self) -> &Evaluator {
        &self.evaluator
    }

    /// The hull and the open edges of `mesh`, or none while they are being worked out. A mesh
    /// that no model has is taken in by the first call.
    pub fn mesh_facts(&self, mesh: &Arc<Mesh>) -> Option<Arc<MeshFacts>> {
        let source = MeshSource::Held(Arc::clone(mesh));
        self.facts.of(&self.pool, &source).facts()
    }

    /// The box around the model as it is shown, in world millimetres, or none when it has no
    /// shape.
    pub fn world_box(&self, model: ObjectId) -> Option<Box3> {
        self.shapes().world_box(model)
    }

    /// What commands read from the evaluated shapes.
    pub(crate) fn shapes(&self) -> impl Shapes {
        EngineShapes {
            evaluator: &self.evaluator,
            models: &self.models,
            facts: &self.facts,
            pool: &self.pool,
            tools: &self.tools,
        }
    }

    /// The saved and built-in profiles of machines and resins. Drop the guard before running a
    /// command.
    pub fn library(&self) -> MutexGuard<'_, Library> {
        profiles::lock(&self.library)
    }

    /// Whether every step has its result or has failed, and the meshes of the models have been
    /// read.
    pub fn is_settled(&self) -> bool {
        self.evaluator.is_settled()
            && self.facts.is_settled()
            && self.attachments.is_settled()
            && self.skins_are_settled()
    }

    /// The running jobs and the last ended ones.
    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    /// The runs that ended in a crash and left a project to recover.
    pub fn crashed(&self) -> &[CrashedRun] {
        &self.crashed
    }

    /// Whether the crashed run `run` is still to be recovered or discarded.
    pub fn offers_recovery(&self, run: &str) -> bool {
        files::lock(&self.runs).offered.contains_key(run)
    }

    /// The workers.
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// What is wrong with the project and the saved profiles: what could not be read, the failed
    /// steps, the models that are not closed, have a surface facing the wrong way or cannot be
    /// printed where they stand, the resins made for another machine, the gaps that slicing
    /// closed, and what went wrong in jobs and autosaves.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems: Vec<Problem> = self
            .session
            .load_warnings()
            .iter()
            .map(load_problem)
            .collect();
        for (&model, (steps, _)) in &self.models {
            for &step in steps {
                let text = match self.evaluator.state(model, step).state {
                    StepState::Failed(why) => why,
                    StepState::Unknown => unknown_step(),
                    _ => continue,
                };
                let mut failed = problem(text, Some(model), Some(step));
                let repair = self
                    .session
                    .editor()
                    .document()
                    .object(step)
                    .is_some_and(|step| step.kind().to_string() == REPAIR_STEP);
                if repair {
                    failed.fixes.push(problems::show_open_edges(model, step));
                }
                if let StepState::Failed(why) = self.evaluator.state(model, step).state
                    && problems::is_not_closed(&why)
                {
                    failed.fixes.extend(self.closing(model, steps, step));
                }
                problems.push(failed);
            }
        }
        problems.extend(self.places());
        problems.extend(self.attached_places());
        problems.extend(self.broken_meshes());
        problems.extend(self.foreign_resins());
        problems.extend(slice::lock(&self.slices).problems());
        self.offer_move_in(&mut problems);
        problems.extend(
            self.checks
                .problems(self.session.editor().document(), &self.evaluator),
        );
        problems.extend(problems::unread_profiles(&self.library()));
        problems.extend(
            self.job_problems
                .iter()
                .map(|(.., problem)| problem.clone()),
        );
        let autosave = self.autosave_problem.clone();
        problems.extend(autosave.map(|text| problem(text, None, None)));
        problems
    }

    /// The places of holes, strokes and fills that moved or went, and the holes that meet no
    /// cavity.
    fn places(&self) -> Vec<Problem> {
        let document = self.session.editor().document();
        let mut found = Vec::new();
        for (&model, (steps, _)) in &self.models {
            for &step in steps {
                let info = self.evaluator.state(model, step);
                let Some(object) = document.object(step) else {
                    continue;
                };
                // The item with the number `number` in a list of places of the step.
                let item = |number: u32| {
                    object.values().iter().find_map(|(setting, value)| {
                        let Value::Items(items) = value else {
                            return None;
                        };
                        let item = items.iter().find(|item| item.number == number)?;
                        let what = problems::Placed::of(item.kind.as_str())?;
                        let of = problems::ItemOf {
                            model,
                            step,
                            setting: setting.clone(),
                            number,
                        };
                        Some((of, what))
                    })
                };
                for place in &info.places {
                    let Some((of, what)) = item(place.item) else {
                        continue;
                    };
                    match (place.state, place.to) {
                        (AnchorState::Moved { by_mm }, Some(to)) => {
                            let at = self.on_plate(model, to.at);
                            found.push(problems::place_moved(&of, what, by_mm, at));
                        }
                        (AnchorState::Lost, _) => found.push(problems::place_lost(&of, what)),
                        (AnchorState::Partly, _) => found.push(problems::place_partly(&of)),
                        _ => {}
                    }
                }
                for warning in info.warnings {
                    if warning.key().to_string() != MEETS_NO_CAVITY {
                        continue;
                    }
                    let Some(&Value::Int(number)) =
                        warning.args().get(&vulcan_graph::built_in_name("hole"))
                    else {
                        continue;
                    };
                    let place = info
                        .places
                        .iter()
                        .find(|place| i64::from(place.item) == number);
                    if let Some(to) = place.and_then(|place| place.to)
                        && let Some((of, _)) = item(number as u32)
                    {
                        let at = self.on_plate(model, to.at);
                        found.push(problems::meets_no_cavity(&of, warning, at));
                    }
                }
            }
        }
        found
    }

    /// The attachments of which a place moved or went.
    fn attached_places(&self) -> Vec<Problem> {
        let document = self.session.editor().document();
        self.attachments
            .fared()
            .filter_map(|(model, fared)| {
                let name_of = problems::title(document.object(model)?);
                match fared.state {
                    AnchorState::Held => None,
                    AnchorState::Moved { by_mm } => {
                        let at = self.on_plate(model, fared.here.at);
                        Some(problems::attachment_moved(model, &name_of, by_mm, at))
                    }
                    // An attachment has single places, which are never found partly.
                    AnchorState::Lost | AnchorState::Partly => {
                        Some(problems::attachment_lost(model, &name_of))
                    }
                }
            })
            .collect()
    }

    /// Where the point `at` of `model`, in imported coordinates, is shown on the plate.
    fn on_plate(&self, model: ObjectId, at: DVec3) -> DVec3 {
        let drawn = self.evaluator.drawn(model).and_then(|drawn| {
            let bodies = &drawn.bodies.bodies;
            let part = bodies.iter().find(|body| body.role == BodyRole::Part)?;
            Some(part.placement)
        });
        drawn
            .unwrap_or_else(|| self.evaluator.frames().end(model))
            .transform_point3(at)
    }

    /// The button that helps with the step `failed` of `model`, whose steps are `steps`, when it
    /// could not work because the mesh is not closed: to rebuild in the last Repair step up to it,
    /// or else to add a Repair step before it.
    fn closing(&self, model: ObjectId, steps: &[ObjectId], failed: ObjectId) -> Option<Fix> {
        let document = self.session.editor().document();
        let at = steps.iter().position(|&step| step == failed)?;
        let repair = steps[..=at].iter().rev().copied().find(|&step| {
            document.object(step).is_some_and(|step| {
                step.kind().to_string() == REPAIR_STEP
                    && step.value(&vulcan_graph::built_in_name("on")) != Some(&Value::Bool(false))
            })
        });
        match repair {
            Some(repair) => Some(problems::rebuild(repair)),
            None => Some(problems::repair_before(
                model,
                *steps.get(at.checked_sub(1)?)?,
            )),
        }
    }

    /// The plates whose resin is made for another machine.
    fn foreign_resins(&self) -> impl Iterator<Item = Problem> {
        let document = self.session.editor().document();
        let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
        let plates: Vec<ObjectId> = document
            .objects_of_kind(&kind)
            .map(|plate| plate.id())
            .collect();
        plates.into_iter().filter_map(move |plate| {
            let (resin, own, used) = plate::other_machine(document, plate)?;
            let wanted = format!("{} on {used}", resin.name);
            let copy = self.library().free_name(Kind::Resin, &wanted);
            Some(problems::other_machine(
                plate,
                &resin.name,
                &own,
                &used,
                copy,
            ))
        })
    }

    /// The visible models whose meshes are not closed or have a surface facing the wrong way.
    fn broken_meshes(&self) -> impl Iterator<Item = Problem> {
        let document = self.session.editor().document();
        self.models.keys().filter_map(move |&model| {
            let object = document.object(model)?;
            if !visible(document, model) {
                return None;
            }
            let parts = self.evaluator.parts(model, None).ok()?;
            // Supports are built by the program, so their surfaces are nothing to report.
            let facts = parts
                .iter()
                .filter(|part| part.role != BodyRole::Support)
                .map(|part| {
                    let facts = self.facts.of(&self.pool, &part.mesh).facts()?;
                    Some((part.role, facts))
                })
                .collect::<Option<Vec<_>>>()?;
            let edges = facts.iter().map(|(_, facts)| facts.open_edges).sum();
            if edges > 0 {
                let title = problems::title(object);
                return Some(problems::not_closed(model, &title, edges));
            }
            // A cavity faces inwards as it should.
            facts
                .iter()
                .any(|(role, facts)| *role != BodyRole::Cavity && facts.inward_shells > 0)
                .then(|| problems::wrong_way(model, &problems::title(object)))
        })
    }

    /// Has the facts of every mesh of the models worked out, of what is shown and of what
    /// comes out at the end.
    fn want_facts(&self) {
        for &model in self.models.keys() {
            let shown = self.evaluator.drawn(model).map(|drawn| drawn.bodies);
            for body in shown.iter().flat_map(|made| &made.bodies) {
                let source = MeshSource::Held(Arc::clone(&body.mesh));
                self.facts.of(&self.pool, &source);
            }
            let last = self.evaluator.parts(model, None).unwrap_or_default();
            for part in &last {
                self.facts.of(&self.pool, &part.mesh);
            }
        }
    }

    /// Cancels the running job `id`. `false` when no such job is running.
    pub fn cancel_job(&mut self, id: JobId) -> bool {
        let cancelled = self.jobs.cancel(id);
        slice::lock(&self.slices).poll(&self.jobs, &self.pool);
        cancelled
    }

    /// Takes back the newest history entry if it was recorded under `gesture`.
    pub fn cancel_gesture(&mut self, gesture: GestureId) -> bool {
        let cancelled = self.session.cancel_gesture(gesture);
        self.changed();
        cancelled
    }

    /// The bytes of the mesh files that only the history needs, which clearing it would free.
    pub fn clearable_bytes(&self) -> u64 {
        let editor = self.session.editor();
        let kept = editor.document().meshes();
        editor
            .history()
            .meshes()
            .difference(&kept)
            .filter_map(|&hash| std::fs::metadata(self.meshes.file(hash)).ok())
            .map(|file| file.len())
            .sum()
    }

    /// Sets the function that is called, from any thread, when `pump` has something to do.
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Waker = Arc::new(wake);
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&wake));
        self.pool.set_waker(move || wake());
    }

    /// Ends the run in order: lets running saves finish, cancels every other job and moves the
    /// working folder to the recycle bin.
    pub fn close(mut self) -> Result<(), EngineError> {
        self.finish_jobs()?;
        self.end_run()
    }

    /// Ends the run like `close`, except that a project with unsaved changes stays in its working
    /// folder as a recovery copy, which the next start offers. True when it was kept.
    pub fn close_keeping_changes(mut self) -> Result<bool, EngineError> {
        self.finish_jobs()?;
        if !self.session.editor().is_modified() {
            self.end_run()?;
            return Ok(false);
        }
        self.write_recovery_copy();
        if let Some(problem) = &self.autosave_problem {
            return Err(EngineError::Save(self.session.registry().text(problem)));
        }
        Ok(true)
    }

    /// Cancels every job but the saves and waits for those. Fails when the last save did, which
    /// leaves the newest project unsaved.
    fn finish_jobs(&mut self) -> Result<(), EngineError> {
        let (saves, others): (Vec<_>, Vec<_>) = self
            .jobs
            .iter()
            .filter(|job| job.state == crate::JobState::Running)
            .map(|job| (job.id, is_save(&job.command)))
            .partition(|&(_, is_save)| is_save);
        for (id, _) in others {
            self.jobs.cancel(id);
        }
        // Written before the saves end, so that the message of one that fails knows whether the
        // copy holds the project.
        if !saves.is_empty() {
            self.write_recovery_copy();
        }
        let mut failed = None;
        for (id, _) in saves {
            loop {
                self.pump();
                let state = self
                    .jobs
                    .iter()
                    .find(|job| job.id == id)
                    .map(|job| &job.state);
                match state {
                    Some(crate::JobState::Running) => std::thread::sleep(Duration::from_millis(5)),
                    Some(crate::JobState::Failed(why)) => {
                        failed = Some(why.clone());
                        break;
                    }
                    _ => {
                        failed = None;
                        break;
                    }
                }
            }
        }
        if let Some(why) = failed {
            return Err(EngineError::Save(self.session.registry().text(&why)));
        }
        Ok(())
    }

    /// Discards what the run no longer needs and moves its working folder to the recycle bin.
    fn end_run(mut self) -> Result<(), EngineError> {
        if let Some(mut saving) = self.saving.take() {
            // The folder goes next, so what the autosave writes no longer matters. The wait only
            // gives it time to let go of its files.
            saving.task.cancel();
            let until = Instant::now() + CLOSE_WAIT;
            while saving.task.try_take().is_none() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            take_runs(&saving.recovered)
                .into_iter()
                .for_each(discard_run);
        }
        // A recovered copy that no autosave has replaced yet goes with the run's own folder.
        for run in std::mem::take(&mut self.recovered) {
            self.discard(&run);
        }
        match self.folder.close() {
            // The folder is marked as closed by then, so a later start moves it.
            Err(error @ FolderError::Recycle { .. }) => {
                tracing::warn!(%error, "the working folder stays until a later start");
                Ok(())
            }
            closed => Ok(closed?),
        }
    }

    /// Saves the recovery copy now and waits until it is written.
    fn write_recovery_copy(&mut self) {
        self.outdate_recovery_copy();
        loop {
            self.last_save = None;
            self.autosave();
            if self.saving.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Has the next autosave write the recovery copy anew, whether or not the project has moved
    /// on since the last one.
    fn outdate_recovery_copy(&mut self) {
        // No project has the number 0.
        self.saved.project = 0;
    }

    /// Wakes the owner at `at`, unless a timer already wakes it before then.
    pub(crate) fn wake_at(&mut self, at: Instant) {
        let now = Instant::now();
        if self.timer.is_some_and(|set| set > now && set <= at) {
            return;
        }
        let waker = self.waker.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(wake) = waker.clone() else {
            return;
        };
        drop(waker);
        self.timer = Some(at);
        std::thread::spawn(move || {
            std::thread::sleep(at.saturating_duration_since(now));
            wake();
        });
    }

    /// Takes in what a run changed.
    pub(crate) fn changed(&mut self) {
        self.sync();
        let (discarded, recovered) = {
            let mut runs = files::lock(&self.runs);
            (
                std::mem::take(&mut runs.discarded),
                std::mem::take(&mut runs.recovered),
            )
        };
        // Moving a folder to the recycle bin waits for the system, so not on this thread.
        for run in discarded {
            if let Some(run) = self.take_crashed(&run) {
                std::thread::spawn(move || discard_run(run));
            }
        }
        self.recovered.extend(recovered);
        // A copy that failed is tried again here, not on every pump, so that a lasting fault
        // does not keep the workers writing.
        if self.autosave_problem.is_some() {
            self.outdate_recovery_copy();
        }
        self.autosave();
    }

    /// Takes the crashed run `run` out of those left to recover.
    fn take_crashed(&mut self, run: &str) -> Option<CrashedRun> {
        let at = self.crashed.iter().position(|crashed| crashed.id == run)?;
        Some(self.crashed.remove(at))
    }

    /// Moves the folder of the crashed run `run` to the recycle bin.
    fn discard(&mut self, run: &str) {
        if let Some(run) = self.take_crashed(run) {
            discard_run(run);
        }
    }

    /// Gives the evaluator the document, shown steps and templates when any has changed.
    fn sync(&mut self) {
        let project = self.session.project();
        let document = self.session.editor().document();
        let seen: Seen = (
            project,
            document.revision(),
            self.session.shown().clone(),
            self.session.view_state().templates.clone(),
        );
        let requests = self.session.take_requests();
        if seen == self.seen && requests.is_empty() {
            return;
        }
        let document = self.session.editor().document();
        if project != self.seen.0 {
            self.job_problems.clear();
            self.evaluator.reset();
            self.facts.clear();
            self.checks.clear();
            self.balances.clear();
            self.ghosts.clear();
            self.holes.clear();
            self.skins = Skins::default();
            self.attachments.clear();
            for job in slice::lock(&self.slices).clear() {
                self.jobs.cancel(job);
            }
        }
        let mut steps = Vec::new();
        for request in requests {
            match request {
                // The evaluator has these before it keys the steps.
                Request::Saved(saved) => self.evaluator.take_saved(saved),
                other => steps.push(other),
            }
        }
        self.evaluator.update(document, &seen.2, &seen.3);
        for request in steps {
            match request {
                Request::Stop(model, step) => self.evaluator.stop(model, step),
                Request::RunAgain(model, step) => self.evaluator.run_again(model, step),
                Request::Saved(_) => {}
            }
        }
        self.models = model_steps(document);
        self.tools = scene::tools(document, &self.types);
        self.seen = seen;
        self.want_facts();
        self.refresh_slices();
        self.refresh_checks();
        self.follow_supports();
        self.refresh_shown();
    }

    /// Has the attachments and the meshes with a skin take in the document and the results of the
    /// steps.
    fn refresh_shown(&mut self) {
        let document = self.session.editor().document();
        self.attachments
            .refresh(document, &self.evaluator, &self.pool, &self.meshes);
        self.skins.forget(document, &self.evaluator);
    }

    /// Has the checks, and the balance, take in the document and the results of the steps.
    fn refresh_checks(&mut self) {
        let document = self.session.editor().document();
        let sources = Sources {
            document,
            evaluator: &self.evaluator,
            pool: &self.pool,
            meshes: &self.meshes,
        };
        self.checks.refresh(&sources, &self.tools);
        self.balances.refresh(&sources, &self.tools);
    }

    /// Has the slices read what their plates hold now, and cancels the runs of those that have
    /// changed.
    fn refresh_slices(&mut self) {
        let document = self.session.editor().document();
        let facts = |source: &MeshSource| self.facts.of(&self.pool, source);
        let cancelled =
            slice::lock(&self.slices).refresh(document, &self.evaluator, &facts, &self.tools);
        for job in cancelled {
            self.jobs.cancel(job);
        }
    }

    /// Takes in an ended autosave and starts the next one when the project has moved on. True
    /// when one ended.
    fn autosave(&mut self) -> bool {
        let mut ended = false;
        if let Some(mut saving) = self.saving.take() {
            match saving.task.try_take() {
                None => {
                    self.saving = Some(saving);
                    return false;
                }
                Some(end) => {
                    ended = true;
                    self.saved_recovery_copy(saving, end);
                }
            }
        }
        let results = self.evaluator.saved();
        let key = save_key(&self.session, &results);
        if key == self.saved {
            return ended;
        }
        if let Some(last) = self.last_save
            && last.elapsed() < AUTOSAVE_EVERY
        {
            self.wake_at(last + AUTOSAVE_EVERY);
            return ended;
        }
        let snapshot = Snapshot {
            results,
            ..files::snapshot(&self.session)
        };
        let meshes = Arc::clone(&self.meshes);
        let folder = self.folder.path().to_owned();
        let path = self.session.path();
        let name = project_name(path);
        let original = path.map(ToOwned::to_owned);
        let changed = key.modified;
        let runs = std::mem::take(&mut self.recovered)
            .iter()
            .filter_map(|run| self.take_crashed(run))
            .collect();
        let recovered = Arc::new(Mutex::new(runs));
        let replaced = Arc::clone(&recovered);
        let task = self
            .pool
            .submit(Queue::Background, "engine.autosave", move |task| {
                let text = |error: &dyn std::fmt::Display| error.to_string();
                meshes.write_waiting().map_err(|error| text(&error))?;
                let copy = working_folder::next_copy(&folder).map_err(|error| text(&error))?;
                project::write_small_files(&copy.folder(), &snapshot)
                    .map_err(|error| text(&error))?;
                // A run that is ending has marked its folder closed, which this must not undo.
                task.check().map_err(|_| "it was stopped".to_owned())?;
                copy.record(&name, original.as_deref(), changed)
                    .map_err(|error| text(&error))?;
                // The new copy holds what these did.
                take_runs(&replaced).into_iter().for_each(discard_run);
                Ok(())
            });
        self.saving = Some(Saving { task, recovered });
        self.saved = key;
        self.last_save = Some(Instant::now());
        ended
    }

    /// Takes in how an autosave ended.
    fn saved_recovery_copy(&mut self, saving: Saving, end: TaskEnd<Result<(), String>>) {
        let failed = match end {
            TaskEnd::Done(Ok(())) => None,
            TaskEnd::Done(Err(error)) => Some(error),
            TaskEnd::Cancelled => Some("it was stopped".to_owned()),
            TaskEnd::Panicked(text) => Some(text),
        };
        match failed {
            None => self.autosave_problem = None,
            Some(reason) => {
                tracing::warn!(%reason, "the recovery copy could not be saved");
                // A full disk says "Could not save" itself, which this sentence already says.
                let reason = reason.trim_start_matches("Could not save: ");
                self.autosave_problem = Some(plain(format!(
                    "Could not save the recovery copy: {}.",
                    reason.trim_end_matches('.')
                )));
                // The copies this one was to replace wait for the next.
                for run in take_runs(&saving.recovered) {
                    self.recovered.push(run.id.clone());
                    self.crashed.push(run);
                }
            }
        }
    }
}

/// Moves the folder of `run` to the recycle bin.
fn discard_run(run: CrashedRun) {
    if let Err(error) = run.discard() {
        tracing::warn!(%error, "a recovery copy could not be discarded");
    }
}

/// Takes the crashed runs an autosave has not discarded.
fn take_runs(runs: &Mutex<Vec<CrashedRun>>) -> Vec<CrashedRun> {
    std::mem::take(&mut runs.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Whether `command` saves the project.
fn is_save(command: &CommandId) -> bool {
    [files::SAVE, files::SAVE_AS]
        .iter()
        .any(|id| command.to_string() == *id)
}

/// The name of the project saved in `path`.
pub(crate) fn project_name(path: Option<&std::path::Path>) -> String {
    path.and_then(std::path::Path::file_stem).map_or_else(
        || "Untitled".to_owned(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

fn save_key(session: &Session, results: &[SavedSupports]) -> SaveKey {
    let editor = session.editor();
    SaveKey {
        project: session.project(),
        revision: editor.document().revision(),
        entry: editor.history().current(),
        path: session.path().map(ToOwned::to_owned),
        modified: editor.is_modified(),
        view: session.view_state().clone(),
        results: results
            .iter()
            .map(|result| (result.key, result.versions))
            .collect(),
    }
}

/// The steps and imported mesh of each model.
fn model_steps(document: &Document) -> BTreeMap<ObjectId, (Vec<ObjectId>, Option<MeshHash>)> {
    let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    let mesh = |step: ObjectId| {
        let object = document.object(step)?;
        let (_, value) = object
            .values()
            .iter()
            .find(|(name, _)| name.as_str() == "mesh")?;
        match value {
            Value::Mesh(hash) => Some(*hash),
            _ => None,
        }
    };
    document
        .objects_of_kind(&kind)
        .map(|model| {
            let steps = scene::steps_of(document, model.id());
            let mesh = steps.first().copied().and_then(mesh);
            (model.id(), (steps, mesh))
        })
        .collect()
}

/// The kind of the step that repairs a mesh.
const REPAIR_STEP: &str = "step.repair";

/// The key of the warning of a Drain holes step about a hole that meets no cavity.
const MEETS_NO_CAVITY: &str = "ops.hole_meets_no_cavity";

fn problem(text: Message, model: Option<ObjectId>, step: Option<ObjectId>) -> Problem {
    Problem {
        text,
        model,
        step,
        fixes: Vec::new(),
    }
}

/// What a person is told about a step whose type no loaded mod has.
pub(crate) fn unknown_step() -> Message {
    plain("This step was made by a mod that is not loaded.".to_owned())
}

fn load_problem(warning: &LoadWarning) -> Problem {
    let (text, step) = match warning {
        LoadWarning::UnknownStep(step) => (unknown_step(), Some(*step)),
        LoadWarning::MeshMissing(_) => {
            (plain("A mesh of this project is missing.".to_owned()), None)
        }
        LoadWarning::HistoryLost => (
            plain("The history of this project could not be read.".to_owned()),
            None,
        ),
        LoadWarning::ResultsLost => (
            plain("The saved supports of this project could not be read.".to_owned()),
            None,
        ),
        LoadWarning::ViewLost => (
            plain("The view of this project could not be read.".to_owned()),
            None,
        ),
    };
    problem(text, None, step)
}

/// What the commands read from the evaluator.
pub(crate) struct EngineShapes<'a> {
    evaluator: &'a Evaluator,
    models: &'a BTreeMap<ObjectId, (Vec<ObjectId>, Option<MeshHash>)>,
    facts: &'a FactStore,
    pool: &'a Pool,
    tools: &'a BTreeSet<ObjectId>,
}

impl Shapes for EngineShapes<'_> {
    /// From the hull of `mesh` once that is known, and from all its corners until then.
    fn bounds(&self, mesh: &Arc<Mesh>, placement: &DAffine3) -> Option<Box3> {
        let source = MeshSource::Held(Arc::clone(mesh));
        match self.facts.of(self.pool, &source).facts() {
            Some(facts) => facts.hull.bounds(placement),
            None => placed_bounds(mesh, placement),
        }
    }

    fn world_box(&self, model: ObjectId) -> Option<Box3> {
        if let Some(drawn) = self.evaluator.drawn(model).filter(|drawn| drawn.current) {
            return drawn
                .bodies
                .bodies
                .iter()
                .filter_map(|body| self.bounds(&body.mesh, &body.placement))
                .reduce(Box3::union);
        }
        // Until the result is there, the imported mesh stands where the model ends up. It is not
        // read on this thread: its hull is known, or a worker is on it.
        let (_, mesh) = self.models.get(&model)?;
        let source = MeshSource::Stored((*mesh)?);
        let facts = self.facts.of(self.pool, &source).facts()?;
        facts.hull.bounds(&self.evaluator.frames().end(model))
    }

    fn start_frame(&self, node: ObjectId) -> DAffine3 {
        self.evaluator.frames().start(node)
    }

    fn frame_before(&self, model: ObjectId, step: ObjectId) -> DAffine3 {
        self.evaluator.frames().before(model, step)
    }

    fn end_frame(&self, model: ObjectId) -> DAffine3 {
        self.evaluator.frames().end(model)
    }

    fn passed_frame(&self, node: ObjectId) -> DAffine3 {
        self.evaluator.frames().passed(node)
    }

    fn kept(&self, model: ObjectId, step: ObjectId) -> Result<ParamValues, Message> {
        self.evaluator.kept(model, step)
    }

    fn shape_key(&self, model: ObjectId) -> Option<ShapeKey> {
        self.evaluator.shape_key(model)
    }

    /// A step that cannot do its work, at or before `step`, gives its own reason.
    fn bodies(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Arc<Bodies>, Message> {
        self.check_steps(model, step)?;
        self.evaluator.bodies(model, step)
    }

    fn parts(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Vec<BodyPart>, Message> {
        self.check_steps(model, step)?;
        self.evaluator.parts(model, step)
    }

    fn supports(
        &self,
        model: ObjectId,
        step: Option<ObjectId>,
    ) -> Result<Option<Supports>, Message> {
        self.check_steps(model, step)?;
        self.evaluator.supports(model, step)
    }

    fn tools(&self) -> BTreeSet<ObjectId> {
        self.tools.clone()
    }
}

impl EngineShapes<'_> {
    /// Refuses with the reason of a step, at or before `step`, that cannot do its work.
    fn check_steps(&self, model: ObjectId, step: Option<ObjectId>) -> Result<(), Message> {
        let steps = self.models.get(&model).map_or(&[][..], |(steps, _)| steps);
        for &at in steps {
            match self.evaluator.state(model, at).state {
                StepState::Failed(why) => return Err(why),
                StepState::Unknown => return Err(unknown_step()),
                _ => {}
            }
            if Some(at) == step {
                break;
            }
        }
        Ok(())
    }
}

/// Registers the model, group and plate kinds.
struct SceneMod;

impl Mod for SceneMod {
    fn namespace(&self) -> &str {
        "scene"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let mut catalog = Catalog::default();
        scene::add_scene_kinds(&mut catalog).map_err(RegistryError::Catalog)?;
        for id in [MODEL, GROUP, PLATE] {
            let id = KindId::parse(id).expect("a built-in kind id is valid");
            if let Some(kind) = catalog.kind(&id) {
                register_kind(registrar, kind)?;
            }
        }
        Ok(())
    }
}

/// Registers the message texts of the operations.
struct OpsMod;

impl Mod for OpsMod {
    fn namespace(&self) -> &str {
        "ops"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        vulcan_ops::TEXTS
            .iter()
            .try_for_each(|texts| register_messages(registrar, texts))
    }
}
