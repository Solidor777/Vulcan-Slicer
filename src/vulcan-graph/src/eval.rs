// SPDX-License-Identifier: AGPL-3.0-only
//! Works out the result of every step of every model.
//!
//! An update reads the document and settles everything that needs no work: frames, keys, and where
//! each step's result comes from. Placement steps are matrices applied to a stored result. Shape
//! steps whose results are missing run on the workers, each when its inputs are ready.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::skin::Skin;
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Mesh, MeshHash};
use vulcan_io::{MeshIoError, MeshStore};
use vulcan_support::SupportSet;
use vulcan_task::{Pool, Queue, Task, TaskEnd};

use crate::frames::Frames;
use crate::scene::{self, MODEL, param, target};
use crate::step::{
    InputFrom, PlaceFound, PlacementUse, ShapeStep, StepError, StepType, StepTypes, Work,
};
use crate::{
    Bodies, Body, BodyPart, BodyRole, Document, Message, ObjectId, ParamValues, Supports, Unit,
    Value,
};
use key::{Key, base_key, correction, measures, result_key, snap, versioned, versions_of};
use run::{EVAL, Given, moved, moved_supports, read_back, run_step};
use store::{Store, Stored, StoredBody};

mod key;
mod run;
mod store;
#[cfg(test)]
mod tests;

/// The default limit for results kept in memory, in bytes: a quarter of the computer's memory.
/// None when the system does not tell its memory size.
pub fn default_memory_limit() -> Option<u64> {
    let mut system = sysinfo::System::new().ok()?;
    system.refresh_memory();
    Some(system.total_memory() / 4)
}

/// The English text of each message of this module, by key.
pub const TEXTS: [(&str, &str); 6] = [
    (CRASHED, "This step stopped unexpectedly."),
    (NO_RESULT, "This step has no result yet."),
    (
        INPUT_MISSING,
        "This step has no input. Connect one in the Graph.",
    ),
    (
        KEPT_UNREADABLE,
        "The kept result of this step cannot be read.",
    ),
    (STOPPED, "You stopped this step."),
    (MODEL_GONE, "The model it cuts with is gone."),
];

const CRASHED: &str = "graph.step_crashed";
const NO_RESULT: &str = "graph.no_result";
const INPUT_MISSING: &str = "graph.input_missing";
const KEPT_UNREADABLE: &str = "graph.kept_unreadable";
const STOPPED: &str = "graph.stopped";
const MODEL_GONE: &str = "graph.model_gone";

fn message(key: &str) -> Message {
    Message::parse(key).expect("a built-in message key is valid")
}

/// What tells one shape of a model from another.
pub type ShapeKey = blake3::Hash;

/// The supports a step gave, as the project file keeps them.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedSupports {
    /// The key of the settings and inputs they were made from, without the version of any step.
    /// For a frozen step that is no longer what its settings and inputs give, the key of its kept
    /// result.
    pub key: ShapeKey,
    /// What tells the versions of the step types that made them: that of the step and those of
    /// the steps before it.
    pub versions: ShapeKey,
    /// Their description.
    pub set: Arc<SupportSet>,
    /// One line about the result.
    pub facts: String,
    /// What the person should know about the result.
    pub warnings: Vec<Message>,
}

impl SavedSupports {
    /// Whether this is what a frozen step whose kept result has the key `kept` keeps.
    fn is_kept_as(&self, kept: ShapeKey) -> bool {
        self.key == kept || result_key(self.key, self.versions) == kept
    }
}

/// What the saved supports are held and ordered by.
fn entry_name(result: &SavedSupports) -> ([u8; 32], [u8; 32]) {
    (*result.key.as_bytes(), *result.versions.as_bytes())
}

/// Where the mesh of a body is.
#[derive(Debug, Clone)]
pub enum MeshSource {
    /// In memory.
    Held(Arc<Mesh>),
    /// In the mesh store only, from which reading it is slow.
    Stored(MeshHash),
}

/// The last good result of a model, for the view.
#[derive(Debug, Clone)]
pub struct Drawn {
    /// The bodies on the plate.
    pub bodies: Arc<Bodies>,
    /// Whether they are the result of the model as it is now.
    pub current: bool,
}

/// What a step's row shows.
#[derive(Debug, Clone, PartialEq)]
pub struct StepInfo {
    /// Where its result stands.
    pub state: StepState,
    /// One line about the result.
    pub facts: String,
    /// What the person should know about the result.
    pub warnings: Vec<Message>,
    /// How the places the settings name on the surface fared.
    pub places: Vec<PlaceFound>,
    /// How long the run that made the result took.
    pub time: Option<Duration>,
    /// Whether the step is frozen and what comes before it has changed since.
    pub kept_is_old: bool,
    /// Lines that show where the step failed, in world millimetres; empty unless it failed with
    /// such lines.
    pub marks: Arc<[[DVec3; 2]]>,
    /// Whether the result comes from supports saved by another version of the step type.
    pub older_version: bool,
}

/// Where the result of a step stands.
#[derive(Debug, Clone, PartialEq)]
pub enum StepState {
    /// The result is there.
    Ready,
    /// The step is queued or running.
    Running {
        /// The share of the work done, 0 to 1.
        progress: f32,
    },
    /// An earlier step, named here, has no result yet.
    WaitingFor(ObjectId),
    /// The step cannot do its work.
    Failed(Message),
    /// The step is switched off and passes its input on.
    Off,
    /// The program does not know the step's type.
    Unknown,
}

/// One step of one model, as the last update found it.
struct Node {
    /// What the steps after it put into their keys; `None` when it can have no result.
    key: Option<Key>,
    /// The same without the versions of the step types, for the keys of saved supports.
    plain: Option<Key>,
    /// Which versions of the step types give its result.
    lineage: Lineage,
    /// The stored result it shows, and the matrix that takes it to the plate.
    slot: Option<(Key, DAffine3)>,
    /// The frame after the step.
    frame: DAffine3,
    /// The steps it takes bodies from.
    inputs: Vec<(ObjectId, ObjectId)>,
    /// Whether the stored result is its own and not one passed through.
    owns: bool,
    /// Why it has no result, when that is its own doing.
    problem: Option<StepState>,
    off: bool,
    kept_is_old: bool,
    frozen: bool,
    /// How a shape step that has its inputs was keyed.
    keyed: Option<Keyed>,
}

/// The versions of a step and the steps before it.
#[derive(Clone, Copy, PartialEq)]
struct Lineage {
    /// What tells the versions the program has from others.
    versions: Key,
    /// Whether the record of each of these steps names the version the program has.
    recorded: bool,
}

/// What the key of a shape step's result was made of.
#[derive(Clone, Copy)]
struct Keyed {
    /// The key of its settings and inputs without any version.
    plain: Key,
    /// The versions whose result it is.
    versions: Key,
    /// The key of that result.
    key: Key,
    /// Whether those are not the versions the program has.
    older: bool,
    /// Whether the project keeps the step's supports.
    saves: bool,
}

/// What a step takes from one of its inputs.
#[derive(Clone, Copy, PartialEq)]
struct Source {
    key: Key,
    plain: Key,
    lineage: Lineage,
    /// The stored result it shows, and the matrix that takes it to the plate.
    slot: (Key, DAffine3),
    /// The frame after it.
    frame: DAffine3,
    /// Whether the step is given the spare pieces of the result.
    spare: bool,
}

/// How to make the result of one key.
struct Job {
    step: Arc<dyn StepType>,
    settings: ParamValues,
    /// The stored result of each input, the matrix that takes it to where the step works, and
    /// whether the step is given its spare pieces.
    inputs: Vec<Option<(Key, DAffine3, bool)>>,
    /// The saved supports the step builds its bodies from.
    saved: Option<Arc<SavedSupports>>,
    /// The size and the way up the step is given.
    measures: (DVec3, DVec3),
}

/// Whether the model or group `id` is drawn: neither it nor a model or group it is attached to is
/// hidden.
pub fn visible(document: &Document, id: ObjectId) -> bool {
    std::iter::successors(document.object(id), |object| {
        match object.value(&param("parent")) {
            Some(Value::Ref(Some(parent))) => document.object(*parent),
            _ => None,
        }
    })
    .all(|node| node.value(&param("visible")) != Some(&Value::Bool(false)))
}

struct Chain {
    steps: Vec<ObjectId>,
    /// Where the steps up to the shown one end.
    shown: usize,
    /// The frame the model starts from.
    start: DAffine3,
    visible: bool,
}

/// Why a key has no result.
struct Failure {
    why: Message,
    /// Lines in the coordinates the step works in, millimetres.
    marks: Vec<[Vec3; 2]>,
}

struct Running {
    task: Task<Result<Stored, StepError>>,
    live: bool,
}

/// The results of all steps of a document, kept up to date on the workers.
pub struct Evaluator {
    pool: Pool,
    types: Arc<StepTypes>,
    meshes: Arc<MeshStore>,
    surfaces: Arc<SurfaceCache>,
    frames: Frames,
    chains: BTreeMap<ObjectId, Chain>,
    /// The steps whose results are wanted besides the shown ones.
    templates: BTreeSet<ObjectId>,
    /// By model and step.
    nodes: HashMap<(ObjectId, ObjectId), Node>,
    jobs: HashMap<Key, Job>,
    store: Store,
    /// Why a key has no result, so that it is not tried again.
    errors: HashMap<Key, Failure>,
    running: HashMap<Key, Running>,
    drawn: BTreeMap<ObjectId, (Key, Drawn)>,
    /// The writes of dropped meshes.
    writes: Vec<Task<Result<(), MeshIoError>>>,
    /// The supports of the open project's file, by key and versions.
    saved: BTreeMap<([u8; 32], [u8; 32]), Arc<SavedSupports>>,
}

impl Evaluator {
    /// An evaluator that runs steps of `types` on `pool` and holds results up to `limit_bytes` of
    /// meshes.
    pub fn new(
        pool: Pool,
        types: Arc<StepTypes>,
        meshes: Arc<MeshStore>,
        limit_bytes: u64,
    ) -> Evaluator {
        Evaluator {
            pool,
            types,
            meshes,
            surfaces: Arc::default(),
            frames: Frames::default(),
            chains: BTreeMap::new(),
            templates: BTreeSet::new(),
            nodes: HashMap::new(),
            jobs: HashMap::new(),
            store: Store::new(limit_bytes),
            errors: HashMap::new(),
            running: HashMap::new(),
            drawn: BTreeMap::new(),
            writes: Vec::new(),
            saved: BTreeMap::new(),
        }
    }

    /// Takes in the document, the shown step of each model that shows one before its end, and
    /// the steps that are templates, whose results are made and held like the shown ones. Call it
    /// after every edit and every change of a shown step or a template.
    pub fn update(
        &mut self,
        document: &Document,
        shown: &BTreeMap<ObjectId, ObjectId>,
        templates: &BTreeSet<ObjectId>,
    ) {
        vulcan_prof::scope!(EVAL, "eval.update");
        self.templates.clone_from(templates);
        // A result that is ready is stored before its task can be cancelled.
        self.take_ended();
        self.frames = Frames::of(document, &self.types);
        self.chains.clear();
        self.nodes.clear();
        self.jobs.clear();
        let mut owners = HashMap::new();
        for object in document.objects() {
            if object.kind().name().to_string() != MODEL {
                continue;
            }
            let model = object.id();
            let steps = scene::steps_of(document, model);
            for &step in &steps {
                owners.entry(step).or_insert(model);
            }
            let shown = shown
                .get(&model)
                .and_then(|step| steps.iter().position(|id| id == step))
                .unwrap_or(steps.len().saturating_sub(1));
            let chain = Chain {
                steps,
                shown,
                start: self.frames.start(model),
                visible: visible(document, model),
            };
            self.chains.insert(model, chain);
        }
        let ids: Vec<(ObjectId, ObjectId)> = self
            .chains
            .iter()
            .flat_map(|(&model, chain)| chain.steps.iter().map(move |&step| (model, step)))
            .collect();
        for id in ids {
            self.add_node(document, &owners, id);
            if let Some((slot, _)) = self.nodes[&id].slot {
                self.store.touch(&slot);
            }
        }
        self.drawn
            .retain(|model, _| self.chains.get(model).is_some_and(|chain| chain.visible));
        self.advance();
    }

    /// Takes in the tasks that have ended and starts those that can start now. True when something
    /// changed.
    pub fn pump(&mut self) -> bool {
        vulcan_prof::scope!(EVAL, "eval.pump");
        let changed = self.take_ended();
        if changed {
            self.advance();
        }
        changed
    }

    /// Forgets what was drawn, what failed, what was stopped, what is queued and the saved
    /// supports, for another project: its objects use the same ids. Stored results stay, as their
    /// keys name their content.
    pub fn reset(&mut self) {
        self.drawn.clear();
        self.errors.clear();
        self.running.clear();
        self.saved.clear();
    }

    /// Takes the supports of a project being opened. Call it before [`update`](Evaluator::update).
    pub fn take_saved(&mut self, saved: Vec<SavedSupports>) {
        self.saved = saved
            .into_iter()
            .map(|result| (entry_name(&result), Arc::new(result)))
            .collect();
    }

    /// The supports for the project to keep: of every step of the document that saves them and of
    /// every frozen step, in the order of their keys. A step that has no result for its settings
    /// and inputs gives none.
    pub fn saved(&self) -> Vec<SavedSupports> {
        let mut found = BTreeMap::new();
        for node in self.nodes.values() {
            let saving = node.keyed.filter(|keyed| keyed.saves);
            if node.off || !node.owns || (saving.is_none() && !node.frozen) {
                continue;
            }
            let Some(((slot, _), node_key)) = node.slot.zip(node.key) else {
                continue;
            };
            // A frozen step whose settings or inputs have moved on is found by its kept result.
            let (key, versions) = match saving {
                Some(keyed) if keyed.key == node_key => (keyed.plain, keyed.versions),
                _ => (node_key, node.lineage.versions),
            };
            let result = match self.store.get(&slot) {
                Some(stored) => stored.supports.as_ref().map(|supports| SavedSupports {
                    key,
                    versions,
                    set: Arc::clone(&supports.set),
                    facts: stored.facts.clone(),
                    warnings: stored.warnings.clone(),
                }),
                // Not made yet since the project was opened: what the file held stays.
                None => self
                    .saved
                    .get(&(*key.as_bytes(), *versions.as_bytes()))
                    .map(|result| SavedSupports::clone(result)),
            };
            if let Some(result) = result {
                found.insert(entry_name(&result), result);
            }
        }
        found.into_values().collect()
    }

    /// Ends the run of `step` in `model` when it has no result yet. The step then fails, saying that
    /// it was stopped, for as long as its settings and inputs stay as they are or until
    /// [`run_again`](Evaluator::run_again).
    pub fn stop(&mut self, model: ObjectId, step: ObjectId) {
        // A run may have ended since the last look, and then there is nothing left to stop.
        self.pump();
        let Some(key) = self.own_key(model, step) else {
            return;
        };
        if self.store.get(&key).is_some() || self.errors.contains_key(&key) {
            return;
        }
        let why = message(STOPPED);
        let marks = Vec::new();
        self.errors.insert(key, Failure { why, marks });
        self.running.remove(&key);
        self.advance();
    }

    /// Forgets that `step` in `model` was stopped, so that it runs.
    pub fn run_again(&mut self, model: ObjectId, step: ObjectId) {
        let Some(key) = self.own_key(model, step) else {
            return;
        };
        let stopped = message(STOPPED);
        if self.errors.get(&key).is_some_and(|f| f.why == stopped) {
            self.errors.remove(&key);
            self.advance();
        }
    }

    /// The key of the result `step` in `model` makes itself.
    fn own_key(&self, model: ObjectId, step: ObjectId) -> Option<Key> {
        let node = self.nodes.get(&(model, step)).filter(|node| node.owns)?;
        node.slot.map(|(key, _)| key)
    }

    /// Tries the failed steps again, for when something a step reads has arrived. Stopped steps
    /// stay stopped.
    pub fn retry(&mut self) {
        self.take_ended();
        let stopped = message(STOPPED);
        self.errors.retain(|_, failure| failure.why == stopped);
        self.advance();
    }

    /// What the view draws for `model`: the last good result of its shown step.
    pub fn drawn(&self, model: ObjectId) -> Option<Drawn> {
        self.drawn.get(&model).map(|(_, drawn)| drawn.clone())
    }

    /// What the row of `step` in `model` shows.
    pub fn state(&self, model: ObjectId, step: ObjectId) -> StepInfo {
        let mut info = StepInfo {
            state: StepState::Unknown,
            facts: String::new(),
            warnings: Vec::new(),
            places: Vec::new(),
            time: None,
            kept_is_old: false,
            marks: Arc::default(),
            older_version: false,
        };
        let Some(node) = self.nodes.get(&(model, step)) else {
            return info;
        };
        info.kept_is_old = node.kept_is_old;
        info.older_version =
            !node.off && !node.frozen && node.keyed.is_some_and(|keyed| keyed.older);
        if node.owns
            && let Some(stored) = node.slot.and_then(|(key, _)| self.store.get(&key))
        {
            info.facts.clone_from(&stored.facts);
            info.warnings.clone_from(&stored.warnings);
            info.places.clone_from(&stored.places);
            info.time = stored.time;
        }
        info.state = self.node_state(node);
        if matches!(info.state, StepState::Failed(_))
            && node.owns
            && let Some((key, to_plate)) = node.slot
            && let Some(failure) = self.errors.get(&key)
        {
            let world = |point: Vec3| to_plate.transform_point3(point.as_dvec3());
            info.marks = failure.marks.iter().map(|line| line.map(world)).collect();
        }
        info
    }

    /// The bodies on the plate after `step` of `model`, or after its last step.
    pub fn bodies(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Arc<Bodies>, Message> {
        let (stored, matrix) = self.result(model, step)?;
        let held = match &stored.held {
            Some(held) => Arc::clone(held),
            None => Arc::new(read_back(stored, &self.meshes).map_err(|_| message(NO_RESULT))?),
        };
        Ok(Arc::new(moved(matrix, &held)))
    }

    /// Each of the [`bodies`](Evaluator::bodies), without reading a mesh.
    pub fn parts(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Vec<BodyPart>, Message> {
        let (stored, matrix) = self.result(model, step)?;
        Ok(match &stored.held {
            Some(held) => held
                .bodies
                .iter()
                .map(|body| BodyPart {
                    mesh: MeshSource::Held(Arc::clone(&body.mesh)),
                    placement: matrix * body.placement,
                    role: body.role,
                    skin: body.skin.clone(),
                })
                .collect(),
            None => stored
                .parts
                .iter()
                .map(|part| BodyPart {
                    mesh: MeshSource::Stored(part.hash),
                    placement: matrix * part.placement,
                    role: part.role,
                    skin: part.skin.clone(),
                })
                .collect(),
        })
    }

    /// The description of the supports of the [`bodies`](Evaluator::bodies), without reading a
    /// mesh. `None` without supports.
    pub fn supports(
        &self,
        model: ObjectId,
        step: Option<ObjectId>,
    ) -> Result<Option<Supports>, Message> {
        let (stored, matrix) = self.result(model, step)?;
        Ok(stored
            .supports
            .as_ref()
            .map(|supports| moved_supports(matrix, supports)))
    }

    /// The stored result after `step` of `model`, or after its last step, and the matrix that
    /// takes it to the plate.
    fn result(
        &self,
        model: ObjectId,
        step: Option<ObjectId>,
    ) -> Result<(&Stored, DAffine3), Message> {
        let none = || message(NO_RESULT);
        let chain = self.chains.get(&model).ok_or_else(none)?;
        let step = step.or(chain.steps.last().copied()).ok_or_else(none)?;
        let node = self.nodes.get(&(model, step)).ok_or_else(none)?;
        if let StepState::Failed(why) = self.node_state(node) {
            return Err(why);
        }
        let (key, matrix) = node.slot.ok_or_else(none)?;
        Ok((self.store.get(&key).ok_or_else(none)?, matrix))
    }

    /// The key of the model's final bodies without their placement: it is the same for as long as
    /// their shape is. `None` when the model can have no result.
    pub fn shape_key(&self, model: ObjectId) -> Option<ShapeKey> {
        let &last = self.chains.get(&model)?.steps.last()?;
        self.nodes.get(&(model, last))?.key
    }

    /// Where every model and group stands.
    pub fn frames(&self) -> &Frames {
        &self.frames
    }

    /// Whether no work is queued or running.
    pub fn is_settled(&self) -> bool {
        self.running.is_empty() && self.writes.is_empty()
    }

    /// The settings that keep the result of `step` in `model` as it is now, for freezing it. Its
    /// meshes are handed to the mesh store.
    pub fn kept(&self, model: ObjectId, step: ObjectId) -> Result<ParamValues, Message> {
        let none = || message(NO_RESULT);
        let node = self.nodes.get(&(model, step)).ok_or_else(none)?;
        if let StepState::Failed(why) = self.node_state(node) {
            return Err(why);
        }
        let key = node.key.ok_or_else(none)?;
        let (slot, matrix) = node.slot.ok_or_else(none)?;
        let stored = self.store.get(&slot).ok_or_else(none)?;
        // The stored result names its meshes, so none of them is hashed here.
        match &stored.held {
            Some(held) => {
                let bodies = held.bodies.iter().chain(&held.spare);
                for (body, part) in bodies.zip(stored.parts.iter().chain(&stored.spare)) {
                    self.meshes.add(part.hash, Arc::clone(&body.mesh));
                }
            }
            None => {
                let mut all = stored.parts.iter().chain(&stored.spare);
                if !all.all(|part| self.meshes.has(part.hash)) {
                    return Err(none());
                }
            }
        }
        let to_parent = self.chains[&model].start.inverse();
        let mut meshes = Vec::new();
        let mut numbers = Vec::new();
        let mut roles = Vec::new();
        let mut skins = Vec::new();
        // A frozen step divides nothing, so what it keeps is stored as it stands without.
        let undivided = self.frames.undivided(model, step);
        let mut keep = |matrix: DAffine3| {
            let kept = to_parent * undivided * matrix;
            numbers.extend(kept.to_cols_array().map(Value::number));
        };
        keep(matrix * stored.frame);
        for part in stored.parts.iter().chain(&stored.spare) {
            meshes.push(Value::Mesh(part.hash));
            roles.push(Value::Choice(part.role.id().to_owned()));
            let skin = part.skin.as_deref().map_or_else(String::new, |skin| {
                serde_json::to_string(skin).expect("a skin is plain data")
            });
            skins.push(Value::Text(skin));
            keep(matrix * part.placement);
        }
        let spare = stored.spare.len() as i64;
        // A step that passes a result through says nothing of its own.
        let facts = if node.owns {
            stored.facts.clone()
        } else {
            String::new()
        };
        let time = stored.time.filter(|_| node.owns).unwrap_or_default();
        Ok(ParamValues::from([
            (param("kept_meshes"), Value::List(meshes)),
            (param("kept_frames"), Value::List(numbers)),
            (param("kept_key"), Value::Text(key.to_hex().to_string())),
            (param("kept_roles"), Value::List(roles)),
            (param("kept_skins"), Value::List(skins)),
            (param("kept_spare"), Value::Int(spare)),
            (param("kept_facts"), Value::Text(facts)),
            (
                param("kept_time"),
                Value::Number {
                    value: time.as_secs_f64(),
                    unit: Unit::Second,
                },
            ),
        ]))
    }

    /// Works out the node `id`, and first those it takes bodies from.
    fn add_node(
        &mut self,
        document: &Document,
        owners: &HashMap<ObjectId, ObjectId>,
        id: (ObjectId, ObjectId),
    ) {
        if self.nodes.contains_key(&id) {
            return;
        }
        let (model, step) = id;
        let frame = self.frames.received(model, step);
        let mut node = Node {
            key: None,
            plain: None,
            lineage: Lineage {
                versions: versions_of(&[], None),
                recorded: true,
            },
            slot: None,
            frame,
            inputs: Vec::new(),
            owns: false,
            problem: None,
            off: false,
            kept_is_old: false,
            frozen: false,
            keyed: None,
        };
        let object = document.object(step);
        let step_type = object
            .and_then(|object| self.types.get(object.kind()))
            .cloned();
        let (Some(object), Some(step_type)) = (object, step_type) else {
            node.problem = Some(StepState::Unknown);
            self.nodes.insert(id, node);
            return;
        };
        // Each link of the step: `None` when it is not set, `Some(None)` when it has no result.
        let mut inputs = Vec::new();
        for (index, input) in step_type.inputs().iter().enumerate() {
            let Some(mut from) = target(document, step, &input.name) else {
                if input.needed {
                    node.problem = Some(StepState::Failed(message(INPUT_MISSING)));
                }
                inputs.push(None);
                continue;
            };
            // For a model input, takes the model's result to where this step sees the model.
            let mut brought = None;
            if input.from == InputFrom::Model {
                let other = from;
                let end = self
                    .chains
                    .contains_key(&other)
                    .then(|| scene::read_end(document, step, other))
                    .flatten();
                let Some(end) = end else {
                    node.problem = Some(StepState::Failed(message(MODEL_GONE)));
                    inputs.push(None);
                    continue;
                };
                // Copies share their steps, so the first model that holds this one says where
                // the other stands, and they share the result.
                let first = owners[&step];
                let between = self.frames.level(first).inverse() * self.frames.level(other);
                brought = Some((other, between));
                from = end;
            }
            // The first input is the step before it in the same model; a later one belongs to the
            // model that holds it.
            let owner = match brought {
                Some((other, _)) => Some(other),
                None if index == 0 => Some(model),
                None => owners.get(&from).copied(),
            };
            let Some(owner) = owner else {
                node.inputs.push((model, from));
                inputs.push(Some(None));
                continue;
            };
            self.add_node(document, owners, (owner, from));
            node.inputs.push((owner, from));
            let source = &self.nodes[&(owner, from)];
            // Takes the source's result, as it stands on the plate, to where this step takes it.
            let onto = brought.map_or(DAffine3::IDENTITY, |(_, between)| {
                frame * between * source.frame.inverse()
            });
            // The step from which the model is turned and raised for its supports takes its input
            // there.
            let onto = if index == 0 && self.frames.turns_before(model) == Some(step) {
                frame * source.frame.inverse()
            } else {
                onto
            };
            let keys = source.key.zip(source.plain).zip(source.slot);
            // A step that is off passes its input on. The spare pieces in that are an earlier
            // step's, which an Other piece of this one does not get, and its keys say so.
            let spare = !(source.off && *object.kind() == scene::kind(scene::OTHER_PIECE));
            let keyed = |key: Key| {
                if spare {
                    key
                } else {
                    blake3::keyed_hash(key.as_bytes(), b"without spare pieces")
                }
            };
            inputs.push(Some(keys.map(|((key, plain), (slot, to_plate))| Source {
                key: keyed(key),
                plain: keyed(plain),
                lineage: source.lineage,
                slot: (slot, onto * to_plate),
                frame: onto * source.frame,
                spare,
            })));
        }
        let blocked = node.problem.is_some() || inputs.contains(&Some(None));
        let inputs: Vec<Option<Source>> = inputs.into_iter().map(Option::flatten).collect();
        let first = inputs.first().copied().flatten();
        let versions: Vec<Option<Key>> = inputs
            .iter()
            .map(|input| input.map(|input| input.lineage.versions))
            .collect();
        let recorded = inputs.iter().flatten().all(|input| input.lineage.recorded);
        let own = step_type.version();
        let names_own = object.value(&param("version")) == Some(&Value::Int(own.into()));
        node.lineage = Lineage {
            versions: versions_of(&versions, Some(own)),
            recorded: recorded && names_own,
        };
        if object.value(&param("on")) == Some(&Value::Bool(false)) {
            node.off = true;
            node.problem = None;
            if let Some(input) = first {
                node.lineage = input.lineage;
            }
            node.key = first.map(|input| input.key);
            node.plain = first.map(|input| input.plain);
            node.slot = first.map(|input| input.slot);
        } else {
            match step_type.work() {
                Work::Placement(_) => {
                    let matrix = self.frames.matrix(model, step);
                    node.frame = matrix * frame;
                    if !blocked {
                        node.key = first.map(|input| input.key);
                        node.plain = first.map(|input| input.plain);
                        node.slot = first.map(|input| (input.slot.0, matrix * input.slot.1));
                    }
                }
                // The evaluator does not run such a step.
                Work::OnCommand => {}
                Work::Shape(shape) => {
                    node.owns = true;
                    if !blocked {
                        let lineage = node.lineage;
                        let reads = shape.reads(object.values());
                        let end = self.frames.end(model);
                        let (keyed, to_plate) = self.add_job(
                            &step_type,
                            shape,
                            object,
                            (reads, frame, end),
                            &inputs,
                            lineage,
                        );
                        node.keyed = Some(keyed);
                        node.key = Some(keyed.key);
                        // Saved supports of other versions are another result to the steps after.
                        node.plain = Some(if keyed.saves { keyed.key } else { keyed.plain });
                        node.slot = Some((keyed.key, to_plate));
                    }
                }
            }
            if object.value(&param("frozen")) == Some(&Value::Bool(true)) {
                self.freeze(model, object, &mut node);
            }
        }
        self.nodes.insert(id, node);
    }

    /// What the key of a shape step's result was made of, and the matrix that puts the result back
    /// on the plate; records how to make it.
    fn add_job(
        &mut self,
        step: &Arc<dyn StepType>,
        shape: &dyn ShapeStep,
        object: &crate::Object,
        (reads, frame, end): (PlacementUse, DAffine3, DAffine3),
        inputs: &[Option<Source>],
        lineage: Lineage,
    ) -> (Keyed, DAffine3) {
        let (take_off, put_back) = correction(reads, frame);
        let (size, up) = measures(reads, end);
        let keyed_measures: &[DVec3] = match reads {
            PlacementUse::Size => &[size],
            PlacementUse::SizeAndUp => &[size, up],
            _ => &[],
        };
        let base = |key_of: fn(&Source) -> Key| {
            let relative: Vec<Option<(Key, DAffine3)>> = inputs
                .iter()
                .map(|input| input.map(|input| (key_of(&input), frame.inverse() * input.frame)))
                .collect();
            let placed = snap(take_off * frame);
            base_key(&**step, object, placed, &relative, keyed_measures)
        };
        let plain = base(|input| input.plain);
        let saves = shape.saves();
        let saved = saves.then(|| self.saved_for(plain, lineage)).flatten();
        let versions = saved
            .as_ref()
            .map_or(lineage.versions, |saved| saved.versions);
        let key = if saves {
            result_key(plain, versions)
        } else {
            versioned(base(|input| input.key), step.version())
        };
        let keyed = Keyed {
            plain,
            versions,
            key,
            older: versions != lineage.versions,
            saves,
        };
        self.jobs.entry(key).or_insert_with(|| Job {
            step: Arc::clone(step),
            settings: object.values().clone(),
            inputs: inputs
                .iter()
                .map(|input| {
                    input.map(|Source { slot, spare, .. }| (slot.0, take_off * slot.1, spare))
                })
                .collect(),
            saved,
            measures: (size, up),
        });
        (keyed, put_back)
    }

    /// The saved supports for the settings and inputs whose key is `plain`. Where every record
    /// names the program's version, only what these versions made; otherwise the person has not
    /// asked for them, and supports of other versions come first.
    fn saved_for(&self, plain: Key, lineage: Lineage) -> Option<Arc<SavedSupports>> {
        let plain = *plain.as_bytes();
        let current = self.saved.get(&(plain, *lineage.versions.as_bytes()));
        if lineage.recorded {
            return current.cloned();
        }
        self.saved
            .range((plain, [0; 32])..=(plain, [u8::MAX; 32]))
            .map(|(_, saved)| saved)
            .find(|saved| saved.versions != lineage.versions)
            .or(current)
            .cloned()
    }

    /// Replaces what `node` would make with the result saved in the step, when it has one.
    fn freeze(&mut self, model: ObjectId, object: &crate::Object, node: &mut Node) {
        let list = |name: &str| match object.value(&param(name)) {
            Some(Value::List(items)) => items.as_slice(),
            _ => &[],
        };
        let numbers: Vec<f64> = list("kept_frames")
            .iter()
            .filter_map(|item| match item {
                Value::Number { value, .. } => Some(*value),
                _ => None,
            })
            .collect();
        let mut matrices = numbers
            .as_chunks::<12>()
            .0
            .iter()
            .map(DAffine3::from_cols_array);
        let Some(frame) = matrices.next() else {
            return;
        };
        let meshes: Vec<blake3::Hash> = list("kept_meshes")
            .iter()
            .filter_map(|item| match item {
                Value::Mesh(hash) => Some(*hash),
                _ => None,
            })
            .collect();
        let roles: Option<Vec<BodyRole>> = list("kept_roles")
            .iter()
            .map(|item| match item {
                Value::Choice(id) => BodyRole::from_id(id),
                _ => None,
            })
            .collect();
        let Some(roles) = roles else {
            return;
        };
        let skins = list("kept_skins")
            .iter()
            .map(|item| match item {
                Value::Text(text) if !text.is_empty() => {
                    serde_json::from_str::<Skin>(text).ok().map(Arc::new)
                }
                _ => None,
            })
            // A result kept without the list has no skins.
            .chain(std::iter::repeat_with(|| None));
        let spare = match object.value(&param("kept_spare")) {
            Some(Value::Int(count)) => usize::try_from(*count).unwrap_or(0),
            _ => 0,
        };
        let kept_key = match object.value(&param("kept_key")) {
            Some(Value::Text(text)) => blake3::Hash::from_hex(text).ok(),
            _ => None,
        };
        let slot = key::kept_key(&meshes, &numbers);
        // Results with the same meshes can differ in their description, which the saved key tells.
        let slot = kept_key.map_or(slot, |kept| {
            blake3::keyed_hash(kept.as_bytes(), slot.as_bytes())
        });
        if self.store.get(&slot).is_none() {
            let mut parts: Vec<StoredBody> = meshes
                .iter()
                .zip(matrices)
                .zip(roles)
                .zip(skins)
                .map(|(((&hash, placement), role), skin)| StoredBody {
                    hash,
                    placement,
                    role,
                    skin,
                })
                .collect();
            let spare = parts.split_off(parts.len().saturating_sub(spare));
            // The mesh of the supports stands where their description does.
            let support_at = parts
                .iter()
                .find(|part| part.role == BodyRole::Support)
                .map(|part| part.placement);
            let from_file = kept_key.and_then(|key| {
                // Entries of one kept result hold the same description.
                self.saved.values().find(|result| result.is_kept_as(key))
            });
            let mut kept = Stored::dropped(frame, parts, spare);
            // The description stands to the kept frame as it stood to the frame of the result
            // that was kept.
            kept.supports = kept_key
                .and_then(|key| self.store.get(&key))
                .and_then(|result| {
                    let supports = result.supports.as_ref()?;
                    Some(moved_supports(frame * result.frame.inverse(), supports))
                })
                .or_else(|| {
                    Some(Supports {
                        set: Arc::clone(&from_file?.set),
                        placement: support_at?,
                    })
                });
            // A step that made its result keeps what that run said about it.
            let made = node.slot.filter(|_| node.owns);
            if let Some(made) = made.and_then(|(key, _)| self.store.get(&key)) {
                kept.facts.clone_from(&made.facts);
                kept.warnings.clone_from(&made.warnings);
                kept.places.clone_from(&made.places);
                kept.time = made.time;
            } else if let Some(result) = from_file {
                kept.facts.clone_from(&result.facts);
                kept.warnings.clone_from(&result.warnings);
            }
            // What the step saved of itself comes first.
            if let Some(Value::Text(facts)) = object.value(&param("kept_facts"))
                && !facts.is_empty()
            {
                kept.facts.clone_from(facts);
            }
            if let Some(&Value::Number { value, .. }) = object.value(&param("kept_time"))
                && value > 0.0
            {
                kept.time = Duration::try_from_secs_f64(value).ok();
            }
            self.store.insert(slot, kept);
        }
        let start = self.chains[&model].start;
        // A placement step passes its input's key on, so only the frame tells that it has moved.
        node.kept_is_old = node.key != kept_key || !node.frame.abs_diff_eq(start * frame, 1e-6);
        node.key = kept_key.or(Some(slot));
        node.plain = node.key;
        node.frozen = true;
        node.slot = Some((slot, start));
        node.frame = start * frame;
        node.owns = true;
        node.problem = None;
    }

    fn node_state(&self, node: &Node) -> StepState {
        if node.off {
            return StepState::Off;
        }
        if let Some(problem) = &node.problem {
            return problem.clone();
        }
        if let Some((key, _)) = node.slot {
            if let Some(failure) = self.errors.get(&key) {
                if node.owns {
                    return StepState::Failed(failure.why.clone());
                }
            } else if self.store.get(&key).is_some() {
                return StepState::Ready;
            } else if let Some(running) = self.running.get(&key)
                && node.owns
            {
                return StepState::Running {
                    progress: running.task.progress(),
                };
            }
        }
        let ready = |id: &(ObjectId, ObjectId)| {
            self.nodes
                .get(id)
                .and_then(|node| node.slot)
                .is_some_and(|(key, _)| {
                    !self.errors.contains_key(&key) && self.store.get(&key).is_some()
                })
        };
        let Some(&(mut waits)) = node.inputs.iter().find(|id| !ready(id)) else {
            // Queued.
            return StepState::Running { progress: 0.0 };
        };
        // Back to the step that holds the others up.
        while let Some(node) = self.nodes.get(&waits)
            && node.problem.is_none()
            && let Some(&earlier) = node.inputs.iter().find(|id| !ready(id))
        {
            waits = earlier;
        }
        StepState::WaitingFor(waits.1)
    }

    /// Stores what the ended tasks made. True when any task had ended.
    fn take_ended(&mut self) -> bool {
        let ended: Vec<(Key, TaskEnd<Result<Stored, StepError>>)> = self
            .running
            .iter_mut()
            .filter_map(|(&key, running)| running.task.try_take().map(|end| (key, end)))
            .collect();
        let mut changed = !ended.is_empty();
        for (key, end) in ended {
            self.running.remove(&key);
            match end {
                TaskEnd::Done(Ok(stored)) => self.store.insert(key, stored),
                TaskEnd::Done(Err(StepError::Failed(why))) => {
                    let marks = Vec::new();
                    self.errors.insert(key, Failure { why, marks });
                }
                TaskEnd::Done(Err(StepError::FailedAt { why, marks })) => {
                    self.errors.insert(key, Failure { why, marks });
                }
                // A dropped result that could not be read back ends like this: forgetting it has
                // it made again.
                TaskEnd::Done(Err(StepError::Cancelled)) => self.store.remove(&key),
                TaskEnd::Cancelled => {}
                TaskEnd::Panicked(text) => {
                    tracing::error!("a step stopped unexpectedly: {text}");
                    let failure = Failure {
                        why: message(CRASHED),
                        marks: Vec::new(),
                    };
                    self.errors.insert(key, failure);
                }
            }
        }
        self.writes.retain_mut(|task| {
            let Some(end) = task.try_take() else {
                return true;
            };
            changed = true;
            if let TaskEnd::Done(Err(error)) = end {
                tracing::error!("dropped results could not be written: {error}");
            }
            false
        });
        changed
    }

    /// Starts and cancels tasks to match what is wanted now, renews what is drawn, and drops
    /// results above the limit.
    fn advance(&mut self) {
        let wanted = self.wanted();
        self.running.retain(|key, _| wanted.contains_key(key));
        for (&key, &live) in &wanted {
            self.start(key, live);
        }
        self.redraw();
        let mut pinned: HashSet<Key> = self.drawn.values().map(|(key, _)| *key).collect();
        for (&model, chain) in self.chains.iter().filter(|(_, chain)| chain.visible) {
            let held = chain
                .steps
                .iter()
                .filter(|step| self.templates.contains(step))
                .filter_map(|&step| self.nodes[&(model, step)].slot);
            pinned.extend(held.map(|(key, _)| key));
        }
        for key in wanted.keys().filter(|key| self.store.get(key).is_none()) {
            if let Some(job) = self.jobs.get(key) {
                pinned.extend(job.inputs.iter().flatten().map(|&(input, ..)| input));
            }
        }
        let freed = self.store.trim(&pinned);
        if !freed.is_empty() {
            for (hash, mesh) in freed {
                self.meshes.add(hash, mesh);
            }
            let meshes = Arc::clone(&self.meshes);
            self.writes.push(self.pool.submit(
                Queue::Background,
                "eval.write_dropped",
                move |_| meshes.write_waiting(),
            ));
        }
    }

    /// The keys whose results must be in memory or made, and whether each is for what is shown.
    /// Templates are wanted after everything that is shown.
    fn wanted(&self) -> HashMap<Key, bool> {
        let mut wanted = HashMap::new();
        for (&model, chain) in &self.chains {
            for (index, &step) in chain.steps.iter().enumerate() {
                let node = &self.nodes[&(model, step)];
                let Some((key, _)) = node.slot else {
                    continue;
                };
                let shown = chain.visible && index == chain.shown;
                let template = chain.visible && self.templates.contains(&step);
                let stored = self.store.get(&key);
                // A kept result that was saved without its facts is read back to count them.
                let uncounted = chain.visible
                    && node.frozen
                    && stored.is_some_and(|stored| stored.facts.is_empty());
                // A hidden model is made, but a dropped result of it is not read back: nothing
                // draws it.
                if shown || template || uncounted || stored.is_none() {
                    let live = chain.visible && index <= chain.shown && (shown || stored.is_none());
                    self.want(&mut wanted, key, live);
                }
            }
        }
        wanted
    }

    fn want(&self, wanted: &mut HashMap<Key, bool>, key: Key, live: bool) {
        if wanted.get(&key).is_some_and(|&before| before || !live) {
            return;
        }
        wanted.insert(key, live);
        if self.store.get(&key).is_none()
            && !self.errors.contains_key(&key)
            && let Some(job) = self.jobs.get(&key)
        {
            for &(input, ..) in job.inputs.iter().flatten() {
                self.want(wanted, input, live);
            }
        }
    }

    /// Submits the task for `key`, if it needs one and its inputs are in memory.
    fn start(&mut self, key: Key, live: bool) {
        if self.errors.contains_key(&key) {
            return;
        }
        if let Some(running) = self.running.get(&key) {
            // Work that is now shown moves to the earlier queue, unless it has already got on.
            if running.live || !live || running.task.progress() > 0.0 {
                return;
            }
        }
        let queue = if live {
            Queue::LivePreview
        } else {
            Queue::Background
        };
        let meshes = Arc::clone(&self.meshes);
        let surfaces = Arc::clone(&self.surfaces);
        let task = match self.store.get(&key) {
            Some(stored) if stored.held.is_some() => return,
            Some(stored) => {
                let mut stored = stored.clone();
                // A saved result of a frozen step has no job that could make it again.
                let again = self.jobs.contains_key(&key);
                self.pool.submit(queue, "eval.read_back", move |_| {
                    match read_back(&stored, &meshes) {
                        Ok(bodies) => {
                            if !again && stored.facts.is_empty() {
                                let faces = bodies.bodies.iter().map(|body| body.mesh.faces.len());
                                let count = grouped(faces.sum::<usize>() as u64);
                                stored.facts = format!("{count} triangles");
                            }
                            stored.held = Some(Arc::new(bodies));
                            Ok(stored)
                        }
                        Err(error) => {
                            tracing::warn!("a result cannot be read back: {error}");
                            Err(if again {
                                StepError::Cancelled
                            } else {
                                StepError::Failed(message(KEPT_UNREADABLE))
                            })
                        }
                    }
                })
            }
            None => {
                let Some(job) = self.jobs.get(&key) else {
                    return;
                };
                let mut inputs = Vec::new();
                for input in &job.inputs {
                    let held = match input {
                        Some((from, matrix, spare)) => {
                            let held = self.store.get(from).and_then(|stored| stored.held.clone());
                            let Some(mut held) = held else {
                                return;
                            };
                            if !spare {
                                Arc::make_mut(&mut held).spare.clear();
                            }
                            Some((held, *matrix))
                        }
                        None => None,
                    };
                    inputs.push(held);
                }
                let step = Arc::clone(&job.step);
                let settings = job.settings.clone();
                let saved = job.saved.clone();
                let measures = job.measures;
                self.pool.submit(queue, "eval.step", move |context| {
                    let saved = saved.as_deref();
                    let given = Given {
                        inputs: &inputs,
                        measures,
                    };
                    run_step(&*step, &settings, given, &meshes, &surfaces, saved, context)
                })
            }
        };
        self.running.insert(key, Running { task, live });
    }

    /// Takes the results of the shown steps that are in memory; the others keep what they drew.
    fn redraw(&mut self) {
        for (&model, chain) in self.chains.iter().filter(|(_, chain)| chain.visible) {
            let result = chain
                .steps
                .get(chain.shown)
                .and_then(|&step| self.nodes[&(model, step)].slot)
                .filter(|(key, _)| !self.errors.contains_key(key))
                .and_then(|(key, matrix)| {
                    let held = self.store.get(&key)?.held.as_ref()?;
                    Some((key, moved(matrix, held)))
                });
            match (result, self.drawn.get_mut(&model)) {
                (Some((key, bodies)), Some((drawn_key, drawn))) => {
                    *drawn_key = key;
                    // The view keeps its buffers while the bodies are the same ones.
                    if !same(&drawn.bodies, &bodies) {
                        drawn.bodies = Arc::new(bodies);
                    }
                    drawn.current = true;
                }
                (Some((key, bodies)), None) => {
                    let drawn = Drawn {
                        bodies: Arc::new(bodies),
                        current: true,
                    };
                    self.drawn.insert(model, (key, drawn));
                }
                (None, Some((_, drawn))) => drawn.current = false,
                (None, None) => {}
            }
        }
    }
}

/// A count with a comma between each group of three digits.
pub fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Whether two sets of bodies hold the same meshes and description at the same places, without
/// reading them.
fn same(a: &Bodies, b: &Bodies) -> bool {
    let supports = match (&a.supports, &b.supports) {
        (Some(a), Some(b)) => Arc::ptr_eq(&a.set, &b.set) && a.placement == b.placement,
        (a, b) => a.is_none() && b.is_none(),
    };
    let bodies = |a: &[Body], b: &[Body]| {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                Arc::ptr_eq(&a.mesh, &b.mesh)
                    && a.placement == b.placement
                    && a.role == b.role
                    && a.skin.as_ref().map(Arc::as_ptr) == b.skin.as_ref().map(Arc::as_ptr)
            })
    };
    supports && a.frame == b.frame && bodies(&a.bodies, &b.bodies) && bodies(&a.spare, &b.spare)
}
