// SPDX-License-Identifier: AGPL-3.0-only
//! Works out the result of every step of every model.
//!
//! An update reads the document and settles everything that needs no work: frames, keys, and where
//! each step's result comes from. Placement steps are matrices applied to a stored result. Shape
//! steps whose results are missing run on the workers, each when its inputs are ready.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::{Mesh, MeshHash};
use vulcan_io::{MeshIoError, MeshStore};
use vulcan_task::{Pool, Queue, Task, TaskEnd};

use crate::frames::Frames;
use crate::scene::{self, MODEL, param, target};
use crate::step::{PlacementUse, StepError, StepType, StepTypes, Work};
use crate::{Bodies, BodyRole, Document, Message, ObjectId, ParamValues, Value};
use key::{Key, correction, snap, step_key};
use run::{EVAL, moved, read_back, run_step};
use store::{Store, Stored};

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
pub const TEXTS: [(&str, &str); 4] = [
    (CRASHED, "This step stopped unexpectedly."),
    (NO_RESULT, "This step has no result yet."),
    (INPUT_MISSING, "This step needs an input."),
    (
        KEPT_UNREADABLE,
        "The kept result of this step cannot be read.",
    ),
];

const CRASHED: &str = "graph.step_crashed";
const NO_RESULT: &str = "graph.no_result";
const INPUT_MISSING: &str = "graph.input_missing";
const KEPT_UNREADABLE: &str = "graph.kept_unreadable";

fn message(key: &str) -> Message {
    Message::parse(key).expect("a built-in message key is valid")
}

/// What tells one shape of a model from another.
pub type ShapeKey = blake3::Hash;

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
    /// How long the run that made the result took.
    pub time: Option<Duration>,
    /// Whether the step is frozen and what comes before it has changed since.
    pub kept_is_old: bool,
    /// Lines that show where the step failed, in world millimetres; empty unless it failed with
    /// such lines.
    pub marks: Arc<[[DVec3; 2]]>,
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
}

/// What a step takes from one of its inputs.
#[derive(Clone, Copy, PartialEq)]
struct Source {
    key: Key,
    /// The stored result it shows, and the matrix that takes it to the plate.
    slot: (Key, DAffine3),
    /// The frame after it.
    frame: DAffine3,
}

/// How to make the result of one key.
struct Job {
    step: Arc<dyn StepType>,
    settings: ParamValues,
    /// The stored result of each input, and the matrix that takes it to where the step works.
    inputs: Vec<Option<(Key, DAffine3)>>,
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
    frames: Frames,
    chains: BTreeMap<ObjectId, Chain>,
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
            frames: Frames::default(),
            chains: BTreeMap::new(),
            nodes: HashMap::new(),
            jobs: HashMap::new(),
            store: Store::new(limit_bytes),
            errors: HashMap::new(),
            running: HashMap::new(),
            drawn: BTreeMap::new(),
            writes: Vec::new(),
        }
    }

    /// Takes in the document and the shown step of each model that shows one before its end. Call
    /// it after every edit and every change of a shown step.
    pub fn update(&mut self, document: &Document, shown: &BTreeMap<ObjectId, ObjectId>) {
        vulcan_prof::scope!(EVAL, "eval.update");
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

    /// Forgets what was drawn, what failed and what is queued, for another project: its objects
    /// use the same ids. Stored results stay, as their keys name their content.
    pub fn reset(&mut self) {
        self.drawn.clear();
        self.errors.clear();
        self.running.clear();
    }

    /// Tries the failed steps again, for when something a step reads has arrived.
    pub fn retry(&mut self) {
        self.take_ended();
        self.errors.clear();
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
            time: None,
            kept_is_old: false,
            marks: Arc::default(),
        };
        let Some(node) = self.nodes.get(&(model, step)) else {
            return info;
        };
        info.kept_is_old = node.kept_is_old;
        if node.owns
            && let Some(stored) = node.slot.and_then(|(key, _)| self.store.get(&key))
        {
            info.facts.clone_from(&stored.facts);
            info.warnings.clone_from(&stored.warnings);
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

    /// The mesh and placement of each of the [`bodies`](Evaluator::bodies), without reading a
    /// mesh.
    pub fn parts(
        &self,
        model: ObjectId,
        step: Option<ObjectId>,
    ) -> Result<Vec<(MeshSource, DAffine3)>, Message> {
        let (stored, matrix) = self.result(model, step)?;
        Ok(match &stored.held {
            Some(held) => held
                .bodies
                .iter()
                .map(|body| {
                    let mesh = MeshSource::Held(Arc::clone(&body.mesh));
                    (mesh, matrix * body.placement)
                })
                .collect(),
            None => stored
                .parts
                .iter()
                .map(|&(hash, placement, _)| (MeshSource::Stored(hash), matrix * placement))
                .collect(),
        })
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
                for (body, &(hash, ..)) in held.bodies.iter().zip(&stored.parts) {
                    self.meshes.add(hash, Arc::clone(&body.mesh));
                }
            }
            None => {
                if !stored.parts.iter().all(|&(hash, ..)| self.meshes.has(hash)) {
                    return Err(none());
                }
            }
        }
        let to_parent = self.chains[&model].start.inverse();
        let mut meshes = Vec::new();
        let mut numbers = Vec::new();
        let mut keep = |matrix: DAffine3| {
            numbers.extend((to_parent * matrix).to_cols_array().map(Value::number));
        };
        keep(matrix * stored.frame);
        for &(hash, placement, _) in &stored.parts {
            meshes.push(Value::Mesh(hash));
            keep(matrix * placement);
        }
        Ok(ParamValues::from([
            (param("kept_meshes"), Value::List(meshes)),
            (param("kept_frames"), Value::List(numbers)),
            (param("kept_key"), Value::Text(key.to_hex().to_string())),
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
        let frame = self.frames.before(model, step);
        let mut node = Node {
            key: None,
            slot: None,
            frame,
            inputs: Vec::new(),
            owns: false,
            problem: None,
            off: false,
            kept_is_old: false,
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
            let Some(from) = target(document, step, &input.name) else {
                if input.needed {
                    node.problem = Some(StepState::Failed(message(INPUT_MISSING)));
                }
                inputs.push(None);
                continue;
            };
            // The first input is the step before it in the same model; a later one belongs to the
            // model that holds it.
            let owner = if index == 0 {
                Some(model)
            } else {
                owners.get(&from).copied()
            };
            let Some(owner) = owner else {
                node.inputs.push((model, from));
                inputs.push(Some(None));
                continue;
            };
            self.add_node(document, owners, (owner, from));
            node.inputs.push((owner, from));
            let source = &self.nodes[&(owner, from)];
            inputs.push(Some(source.key.zip(source.slot).map(|(key, slot)| {
                Source {
                    key,
                    slot,
                    frame: source.frame,
                }
            })));
        }
        let blocked = node.problem.is_some() || inputs.contains(&Some(None));
        let inputs: Vec<Option<Source>> = inputs.into_iter().map(Option::flatten).collect();
        let first = inputs.first().copied().flatten();
        if object.value(&param("on")) == Some(&Value::Bool(false)) {
            node.off = true;
            node.problem = None;
            node.key = first.map(|input| input.key);
            node.slot = first.map(|input| input.slot);
        } else {
            match step_type.work() {
                Work::Placement(placing) => {
                    let matrix = placing.matrix(object.values(), frame);
                    node.frame = matrix * frame;
                    if !blocked {
                        node.key = first.map(|input| input.key);
                        node.slot = first.map(|input| (input.slot.0, matrix * input.slot.1));
                    }
                }
                // The evaluator does not run such a step.
                Work::OnCommand => {}
                Work::Shape(shape) => {
                    node.owns = true;
                    if !blocked {
                        let (key, to_plate) =
                            self.add_job(&step_type, shape.reads(), object, frame, &inputs);
                        node.key = Some(key);
                        node.slot = Some((key, to_plate));
                    }
                }
            }
            if object.value(&param("frozen")) == Some(&Value::Bool(true)) {
                self.freeze(model, object, &mut node);
            }
        }
        self.nodes.insert(id, node);
    }

    /// The key of a shape step and the matrix that puts its result back on the plate; records how
    /// to make the result.
    fn add_job(
        &mut self,
        step: &Arc<dyn StepType>,
        reads: PlacementUse,
        object: &crate::Object,
        frame: DAffine3,
        inputs: &[Option<Source>],
    ) -> (Key, DAffine3) {
        let (take_off, put_back) = correction(reads, frame);
        let relative: Vec<Option<(Key, DAffine3)>> = inputs
            .iter()
            .map(|input| input.map(|input| (input.key, frame.inverse() * input.frame)))
            .collect();
        let key = step_key(&**step, object, snap(take_off * frame), &relative);
        self.jobs.entry(key).or_insert_with(|| Job {
            step: Arc::clone(step),
            settings: object.values().clone(),
            inputs: inputs
                .iter()
                .map(|input| input.map(|Source { slot, .. }| (slot.0, take_off * slot.1)))
                .collect(),
        });
        (key, put_back)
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
        let slot = key::kept_key(&meshes, &numbers);
        if self.store.get(&slot).is_none() {
            let parts = meshes
                .iter()
                .zip(matrices)
                .map(|(&hash, placement)| (hash, placement, BodyRole::Part))
                .collect();
            let mut kept = Stored::dropped(frame, parts);
            // A step that made its result keeps what that run said about it.
            let made = node.slot.filter(|_| node.owns);
            if let Some(made) = made.and_then(|(key, _)| self.store.get(&key)) {
                kept.facts.clone_from(&made.facts);
                kept.warnings.clone_from(&made.warnings);
                kept.time = made.time;
            }
            self.store.insert(slot, kept);
        }
        let saved = match object.value(&param("kept_key")) {
            Some(Value::Text(text)) => blake3::Hash::from_hex(text).ok(),
            _ => None,
        };
        let start = self.chains[&model].start;
        // A placement step passes its input's key on, so only the frame tells that it has moved.
        node.kept_is_old = node.key != saved || !node.frame.abs_diff_eq(start * frame, 1e-6);
        node.key = saved.or(Some(slot));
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
        for key in wanted.keys().filter(|key| self.store.get(key).is_none()) {
            if let Some(job) = self.jobs.get(key) {
                pinned.extend(job.inputs.iter().flatten().map(|(input, _)| *input));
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
    fn wanted(&self) -> HashMap<Key, bool> {
        let mut wanted = HashMap::new();
        for (&model, chain) in &self.chains {
            for (index, &step) in chain.steps.iter().enumerate() {
                let Some((key, _)) = self.nodes[&(model, step)].slot else {
                    continue;
                };
                // A hidden model is made, but a dropped result of it is not read back: nothing
                // draws it.
                if (chain.visible && index == chain.shown) || self.store.get(&key).is_none() {
                    self.want(&mut wanted, key, chain.visible && index <= chain.shown);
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
            for &(input, _) in job.inputs.iter().flatten() {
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
        let task = match self.store.get(&key) {
            Some(stored) if stored.held.is_some() => return,
            Some(stored) => {
                let mut stored = stored.clone();
                // A saved result of a frozen step has no job that could make it again.
                let again = self.jobs.contains_key(&key);
                self.pool.submit(queue, "eval.read_back", move |_| {
                    match read_back(&stored, &meshes) {
                        Ok(bodies) => {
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
                        Some((from, matrix)) => {
                            let held = self.store.get(from).and_then(|stored| stored.held.clone());
                            let Some(held) = held else {
                                return;
                            };
                            Some((held, *matrix))
                        }
                        None => None,
                    };
                    inputs.push(held);
                }
                let step = Arc::clone(&job.step);
                let settings = job.settings.clone();
                self.pool.submit(queue, "eval.step", move |context| {
                    run_step(&*step, &settings, &inputs, &meshes, context)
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

/// Whether two sets of bodies hold the same meshes at the same places, without reading the meshes.
fn same(a: &Bodies, b: &Bodies) -> bool {
    a.frame == b.frame
        && a.bodies.len() == b.bodies.len()
        && a.bodies.iter().zip(&b.bodies).all(|(a, b)| {
            Arc::ptr_eq(&a.mesh, &b.mesh) && a.placement == b.placement && a.role == b.role
        })
}
