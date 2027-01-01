// SPDX-License-Identifier: AGPL-3.0-only
//! The layers of each model that is not a tool, drawn for the model alone and checked in the
//! background for loose islands, overhangs, suction cups and trapped resin, and what is wrong with
//! the supports.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::mem::discriminant;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glam::{DAffine3, DMat3, DVec2, DVec3, Vec2};
use vulcan_geom::outlines::{CutPlan, PlateSpot, SolidToCut};
use vulcan_geom::skin::Skin;
use vulcan_geom::{Box3, placed_bounds};
use vulcan_graph::eval::{Evaluator, MeshSource, ShapeKey, StepState, visible};
use vulcan_graph::frames::keeps_upright;
use vulcan_graph::scene::{self, MODEL, SUPPORTS};
use vulcan_graph::{
    Document, KindId, Object, ObjectId, ParamDef, Value, built_in_name as name, copies,
};
use vulcan_io::MeshStore;
use vulcan_profile::support::rule_items;
use vulcan_profile::{Kind, MachineValues, Profile, fields};
use vulcan_resin::checks::{Beyond, Climb, Contacts, Cured, Extent, cure};
use vulcan_resin::raster::{Edges, LayerRuns, Rings, Screen, draw};
use vulcan_resin::repair::{RepairSettings, Repaired, Repairer};
use vulcan_support::find::{spread, widest_reach_mm};
use vulcan_support::{NoStand, fins};
use vulcan_task::{Pool, Queue, Task, TaskContext, TaskEnd};

use crate::issues::{IssueKind, IssueList, IssueShape, SMALL_MM2};
use crate::problems::{self, title};
use crate::slice::{failed_step, mesh_of, repairs, skin_to_cut};
use crate::{Problem, plate};

#[cfg(test)]
mod tests;

/// The empty pixels kept round the model on the screen it is drawn on.
const MARGIN_PX: u32 = 4;

/// How many layers are drawn on the workers before they are read in order; it bounds the drawn
/// layers held at once.
const BATCH: usize = 64;

/// Whether the findings of a model are those of its present shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CheckState {
    /// The layers are still to be checked, or are being checked.
    Checking {
        /// The share of the layers checked, 0 to 1.
        progress: f32,
    },
    /// The findings are those of the model as it is.
    Ready,
    /// The layers could not be checked: the findings are those of an earlier shape, or none.
    Failed,
    /// The model's plate has no printer, whose screen the layers are drawn for: the findings are
    /// those of an earlier shape, or none.
    NoPrinter,
    /// Neither a resin nor a Supports step gives the model a layer height, so its layers are not
    /// drawn and there are no findings.
    NoResin,
}

/// One finding, with its places in the model's imported coordinates, which a move on the plate
/// leaves as they are.
#[derive(Debug)]
pub(crate) struct Find {
    pub(crate) kind: IssueKind,
    /// The layers it is on, counted from 0 at the plate.
    pub(crate) layers: Range<u32>,
    /// The layer `at` lies on: where a cup pulls hardest, else the first it is on.
    pub(crate) layer: u32,
    /// A place of it, halfway up its layer.
    pub(crate) at: DVec3,
    /// Where its Support button puts supports: its place, or places all over a large overhang;
    /// none for a cup or a pocket.
    pub(crate) holds: Vec<DVec3>,
    /// A place inside a hollow on its first layer.
    pub(crate) low: DVec3,
    /// The same on its last layer.
    pub(crate) high: DVec3,
    /// The area of an island or an overhang, mm^2, the force of a cup, newtons, or the volume of
    /// a pocket, mm^3.
    pub(crate) amount: f64,
    /// The empty layers between an island and cured pixels under it, where that few.
    pub(crate) gap_layers: Option<u32>,
    /// The empty layers that an island would be held without: none for another finding and where
    /// leaving them out would not hold it.
    pub(crate) over_empty: Option<Range<u32>>,
    /// Its shape, on a model that stands as it was checked.
    pub(crate) shape: IssueShape,
    /// The box of the shape without its shift, for how it was last turned and scaled.
    pub(crate) boxed: Mutex<Option<(DMat3, Box3)>>,
}

impl Find {
    /// The box around the shape as `to_world` stands it. The corners of the mesh are read only
    /// when the model is turned or scaled anew, not when it is moved.
    pub(crate) fn around(&self, to_world: DAffine3) -> Option<Box3> {
        let turned = to_world.matrix3;
        let mut boxed = self.boxed.lock().unwrap_or_else(PoisonError::into_inner);
        let around = match *boxed {
            Some((of, around)) if of == turned => around,
            _ => {
                let corners = self.shape.mesh.vertices.iter();
                let around = Box3::of(corners.map(|corner| turned * corner.as_dvec3()))?;
                *boxed = Some((turned, around));
                around
            }
        };
        Some(Box3 {
            min: around.min + to_world.translation,
            max: around.max + to_world.translation,
        })
    }
}

/// What the layers of a model hold.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    pub(crate) finds: Vec<Find>,
    /// For each layer from the plate up, whether it cures anything.
    pub(crate) lit: Vec<bool>,
}

/// What the pixels of a check depend on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MadeFrom {
    shape: ShapeKey,
    /// How the model stands, as far as a level move leaves it: the lengths and angles of its
    /// axes, how they rise and the height of its origin, each in millionths.
    stands: [i64; 10],
    pub(crate) layer_mm: f64,
    pixel_mm: [f64; 2],
    /// The fixes that slicing makes to the layers, made before they are read.
    repairs: RepairSettings,
}

/// One model that is not a tool.
pub(crate) struct Held {
    /// Whether its plate has no printer.
    no_printer: bool,
    /// Whether neither a resin nor a Supports step gives it a layer height.
    no_resin: bool,
    /// Whether a step of it failed, so that it has no shape to check.
    pub(crate) broken: bool,
    /// The refresh in which `wanted` last changed: the later, the sooner it is checked.
    since: u64,
    /// What its check is to be made from; none while it is not to be checked.
    pub(crate) wanted: Option<MadeFrom>,
    /// What the last check that ended was made from.
    made_from: Option<MadeFrom>,
    pub(crate) found: Arc<Findings>,
    /// Whether the last check that ended gave no findings.
    failed: bool,
    /// Whether the findings are those of the model as it is.
    pub(crate) state: CheckState,
}

/// The one check under way.
struct Running {
    model: ObjectId,
    made_from: MadeFrom,
    /// Gives nothing when a mesh cannot be read or the check is stopped.
    task: Task<Option<Findings>>,
}

/// What the checks read.
pub(crate) struct Sources<'a> {
    pub(crate) document: &'a Document,
    pub(crate) evaluator: &'a Evaluator,
    pub(crate) pool: &'a Pool,
    pub(crate) meshes: &'a Arc<MeshStore>,
}

/// The checks of the models of the open project, one model checked after another.
#[derive(Default)]
pub(crate) struct Checks {
    models: BTreeMap<ObjectId, Held>,
    running: Option<Running>,
    /// The issues of each plate asked for since something changed.
    lists: Mutex<BTreeMap<ObjectId, Listed>>,
    /// How many times the document or the results of the steps have been taken in.
    refreshes: u64,
}

/// The issues of one plate, and the models whose checks its state speaks of.
pub(crate) struct Listed {
    pub(crate) list: Arc<IssueList>,
    pub(crate) models: Vec<ObjectId>,
}

/// How the checks that stand as `states` stand together: under way while one is, with the mean of
/// their shares, else short of a resin while one is.
pub(crate) fn together(states: impl Iterator<Item = CheckState> + Clone) -> CheckState {
    if states
        .clone()
        .any(|state| matches!(state, CheckState::Checking { .. }))
    {
        let mut count = 0.0_f32;
        let done: f32 = states
            .map(|state| {
                count += 1.0;
                match state {
                    CheckState::Checking { progress } => progress,
                    _ => 1.0,
                }
            })
            .sum();
        CheckState::Checking {
            progress: done / count,
        }
    } else if states.clone().any(|state| state == CheckState::NoResin) {
        CheckState::NoResin
    } else if states.clone().any(|state| state == CheckState::Failed) {
        CheckState::Failed
    } else {
        CheckState::Ready
    }
}

/// What has changed in how the checks stand.
#[derive(Debug, Default)]
struct Published {
    /// A check stands otherwise or is further on.
    any: bool,
    /// A check stands otherwise, beyond how far it is.
    kind: bool,
}

impl Checks {
    /// Every model that is checked, by its id.
    pub(crate) fn models(&self) -> impl Iterator<Item = (ObjectId, &Held)> {
        self.models.iter().map(|(&model, held)| (model, held))
    }

    /// The issues listed since something changed, by their plates.
    pub(crate) fn lists(&self) -> MutexGuard<'_, BTreeMap<ObjectId, Listed>> {
        self.lists.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets every model and stops the check under way.
    pub(crate) fn clear(&mut self) {
        *self = Checks::default();
    }

    /// Takes in a changed document or new results of steps: which models are to be checked and
    /// from what, stopping a check that no longer fits.
    pub(crate) fn refresh(&mut self, sources: &Sources<'_>, tools: &BTreeSet<ObjectId>) {
        let Sources {
            document,
            evaluator,
            ..
        } = *sources;
        let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
        let mut before = std::mem::take(&mut self.models);
        self.refreshes += 1;
        for model in document.objects_of_kind(&kind) {
            let id = model.id();
            if tools.contains(&id) {
                continue;
            }
            let mut held = before.remove(&id).unwrap_or_else(|| Held {
                no_printer: false,
                no_resin: false,
                broken: false,
                since: self.refreshes,
                wanted: None,
                made_from: None,
                found: Arc::default(),
                failed: false,
                state: CheckState::Checking { progress: 0.0 },
            });
            // Once all work has ended, a step that still waits does so for a failed step of
            // another model.
            let stuck = visible(document, id)
                && evaluator.is_settled()
                && scene::steps_of(document, id).into_iter().any(|step| {
                    matches!(evaluator.state(id, step).state, StepState::WaitingFor(_))
                });
            held.broken = stuck || failed_step(document, evaluator, id).is_some();
            let wanted = wanted(document, evaluator, id).filter(|_| !held.broken);
            if wanted != held.wanted {
                held.since = self.refreshes;
            }
            held.wanted = wanted;
            held.no_printer = machine(document, id).is_none();
            held.no_resin = !held.no_printer && checked_layer_mm(document, id).is_none();
            // Without a printer, a layer height or a shape no finding holds, and the next ones
            // have the model checked anew.
            if held.no_printer || held.no_resin || held.broken {
                held.found = Arc::default();
                held.made_from = None;
                held.failed = false;
            }
            self.models.insert(id, held);
        }
        if let Some(running) = &self.running
            && self.models.get(&running.model).and_then(|held| held.wanted)
                != Some(running.made_from)
        {
            // Dropping the task stops it.
            self.running = None;
        }
        self.start(sources);
        self.publish();
        self.lists().clear();
    }

    /// Takes in an ended check and starts the next. True when what is handed out has changed.
    pub(crate) fn poll(&mut self, sources: &Sources<'_>) -> bool {
        let mut ended = false;
        if let Some(mut running) = self.running.take() {
            match running.task.try_take() {
                None => self.running = Some(running),
                Some(end) => {
                    if let Some(held) = self.models.get_mut(&running.model) {
                        // A check that failed is not tried again from the same things.
                        held.made_from = Some(running.made_from);
                        // What an earlier shape held is not true of one that fails.
                        let found = match end {
                            TaskEnd::Done(found) => found,
                            _ => None,
                        };
                        held.failed = found.is_none();
                        held.found = Arc::new(found.unwrap_or_default());
                    }
                    self.start(sources);
                    ended = true;
                }
            }
        }
        let published = self.publish();
        if ended || published.kind {
            self.lists().clear();
        } else if published.any {
            self.restate();
        }
        ended || published.any
    }

    /// Writes how far the checks are into the issues listed, which are otherwise as they were.
    fn restate(&mut self) {
        let lists = self.lists.get_mut().unwrap_or_else(PoisonError::into_inner);
        for listed in lists.values_mut() {
            // A list without models stands as it was made: no check changes it.
            if listed.models.is_empty() {
                continue;
            }
            let held = listed
                .models
                .iter()
                .filter_map(|model| self.models.get(model));
            let state = together(held.map(|held| held.state));
            if listed.list.state != state {
                Arc::make_mut(&mut listed.list).state = state;
            }
        }
    }

    /// Starts the check of the model changed last among those that are due, when none is under
    /// way. While its steps are being worked out, the others wait with it.
    fn start(&mut self, sources: &Sources<'_>) {
        if self.running.is_some() {
            return;
        }
        let Sources {
            document,
            evaluator,
            pool,
            meshes,
        } = *sources;
        let mut due: Vec<(ObjectId, u64, MadeFrom)> = self
            .models
            .iter()
            .filter_map(|(&model, held)| {
                let wanted = held
                    .wanted
                    .filter(|&wanted| held.made_from != Some(wanted))?;
                Some((model, held.since, wanted))
            })
            .collect();
        due.sort_by_key(|&(_, since, _)| Reverse(since));
        for (model, _, made_from) in due {
            let steps = scene::steps_of(document, model);
            let ready = steps.iter().all(|&step| {
                matches!(
                    evaluator.state(model, step).state,
                    StepState::Ready | StepState::Off
                )
            });
            if !ready && !evaluator.is_settled() {
                return;
            }
            // The own Place only says where the model stands on the plate, unless it tilts it.
            let frames = evaluator.frames();
            let own = copies::own_place(document, model)
                .filter(|&own| moves(document, own) && keeps_upright(frames.matrix(model, own)));
            let last = steps.iter().rev().copied().find(|&step| Some(step) != own);
            let Some(Ok(parts)) = last
                .filter(|_| ready)
                .map(|last| evaluator.parts(model, Some(last)))
            else {
                continue;
            };
            let drawn_at = own.map_or_else(|| frames.end(model), |own| frames.before(model, own));
            let to_imported = drawn_at.inverse();
            let contacts = contacts(evaluator, model, last, drawn_at);
            let meshes = Arc::clone(meshes);
            let task = pool.submit(Queue::Background, "engine.checks", move |task| {
                let parts = parts
                    .into_iter()
                    .map(|part| (part.mesh, part.placement, part.skin));
                let parts = parts.collect();
                check(parts, contacts, &meshes, made_from, to_imported, task)
            });
            self.running = Some(Running {
                model,
                made_from,
                task,
            });
            return;
        }
    }

    /// Renews how the check of each model stands.
    fn publish(&mut self) -> Published {
        let mut published = Published::default();
        for (&model, held) in &mut self.models {
            let state = if held.no_printer {
                CheckState::NoPrinter
            } else if held.no_resin {
                CheckState::NoResin
            } else if held.broken {
                CheckState::Failed
            } else if held.wanted.is_some() && held.made_from == held.wanted {
                if held.failed {
                    CheckState::Failed
                } else {
                    CheckState::Ready
                }
            } else {
                let running = self.running.as_ref().filter(|run| run.model == model);
                CheckState::Checking {
                    progress: running.map_or(0.0, |run| run.task.progress()),
                }
            };
            published.any |= held.state != state;
            published.kind |= discriminant(&held.state) != discriminant(&state);
            held.state = state;
        }
        published
    }

    /// What is wrong with the visible models: layers that could not be checked and the spots their
    /// Supports steps could not reach. A support type in use whose tip is too thin for the printer
    /// is named once.
    pub(crate) fn problems(&self, document: &Document, evaluator: &Evaluator) -> Vec<Problem> {
        let mut found = Vec::new();
        // Each thin type by its name and the smallest tip, with the first model it stands on.
        let mut thin = BTreeMap::new();
        for (&model, held) in &self.models {
            let shown = visible(document, model);
            let Some(object) = document.object(model).filter(|_| shown) else {
                continue;
            };
            // A failed step is a problem of its own.
            if held.state == CheckState::Failed && !held.broken {
                found.push(problems::unchecked(model, &title(object)));
            }
            for step in supports_steps(document, model) {
                unreached(evaluator, model, step, &mut found);
            }
            for (type_name, smallest_hundredths) in thin_tips(document, evaluator, model) {
                thin.entry((type_name, smallest_hundredths))
                    .or_insert(model);
            }
        }
        found.extend(thin.into_iter().map(|((type_name, hundredths), model)| {
            problems::thin_tip(model, &type_name, f64::from(hundredths) / 100.0)
        }));
        found
    }
}

/// The fewest pixels across a support tip that prints.
const TIP_PIXELS: f64 = 1.5;

/// The support types that hold `model` with a tip thinner than the printer of its plate makes,
/// each with the smallest tip that prints there, in hundredths of a millimetre.
fn thin_tips(document: &Document, evaluator: &Evaluator, model: ObjectId) -> Vec<(String, u32)> {
    let Some(machine) = machine(document, model).map(|profile| MachineValues::of(&profile)) else {
        return Vec::new();
    };
    let Ok(Some(supports)) = evaluator.supports(model, None) else {
        return Vec::new();
    };
    // The longer side of a pixel decides.
    let pixel_mm = [0, 1]
        .map(|axis| machine.size_mm[axis] / f64::from(machine.pixels[axis]))
        .into_iter()
        .fold(0.0, f64::max);
    let smallest_mm = TIP_PIXELS * pixel_mm;
    if !smallest_mm.is_finite() {
        return Vec::new();
    }
    // Rounded up, past what the arithmetic leaves over.
    let hundredths = (smallest_mm * 100.0 - 1e-6).ceil() as u32;
    let set = &supports.set;
    let tips = set.trees.iter().flat_map(|tree| {
        let nodes = tree.nodes().iter().enumerate();
        nodes
            .filter(|(_, node)| node.point.is_some())
            .map(|(at, _)| tree.head_group(at))
    });
    // A fin touches the model with tips of its type only where it has tines.
    let tines = set
        .fins
        .iter()
        .map(|fin| fin.group)
        .filter(|&group| set.groups[usize::from(group)].size.tines);
    let used: BTreeSet<u16> = tips.chain(tines).collect();
    used.into_iter()
        .map(|group| &set.groups[usize::from(group)].size)
        .filter(|size| f64::from(size.tip_mm) < smallest_mm)
        .map(|size| (size.name.clone(), hundredths))
        .collect()
}

/// The Supports steps of `model` that are on, first to last.
fn supports_steps(document: &Document, model: ObjectId) -> Vec<ObjectId> {
    let mut steps = scene::steps_of(document, model);
    steps.retain(|&step| {
        document.object(step).is_some_and(|step| {
            step.kind().to_string() == SUPPORTS
                && step.value(&name("on")) != Some(&Value::Bool(false))
        })
    });
    steps
}

/// Whether the Place `step` moves what comes into it: it is neither off nor frozen.
fn moves(document: &Document, step: ObjectId) -> bool {
    document.object(step).is_some_and(|step| {
        step.value(&name("on")) != Some(&Value::Bool(false))
            && step.value(&name("frozen")) != Some(&Value::Bool(true))
    })
}

/// The machine of the plate that `model` stands on.
fn machine(document: &Document, model: ObjectId) -> Option<Profile> {
    match document.object(model)?.value(&name("plate"))? {
        &Value::Ref(Some(on)) => plate::machine(document, on),
        _ => None,
    }
}

/// The pull of a suction cup that the printer `machine` is to stay under, newtons.
pub(crate) fn cup_limit_n(machine: &Profile) -> Option<f64> {
    match machine.values.get(&name("cup_limit")) {
        Some(&Value::Number { value, .. }) => Some(value),
        _ => None,
    }
}

/// The height of the layers `model` is checked in, mm: that of its plate's resin, else that of its
/// last Supports step; none while there is neither.
fn checked_layer_mm(document: &Document, model: ObjectId) -> Option<f64> {
    let &Value::Ref(Some(on)) = document.object(model)?.value(&name("plate"))? else {
        return None;
    };
    let millimetres = |step: &Object, setting: &str| match step.value(&name(setting))? {
        &Value::Number { value, .. } if value > 0.0 => Some(value),
        _ => None,
    };
    plate::picked_resin(document, on)
        .and_then(|_| millimetres(plate::slice_step(document, on)?, "layer_height"))
        .or_else(|| {
            let step = *supports_steps(document, model).last()?;
            millimetres(document.object(step)?, "layer")
        })
}

/// What the check of `model` is to be made from: none for a hidden model, one that can have no
/// result and one on a plate without a machine.
fn wanted(document: &Document, evaluator: &Evaluator, model: ObjectId) -> Option<MadeFrom> {
    if !visible(document, model) {
        return None;
    }
    let shape = evaluator.shape_key(model)?;
    let machine = MachineValues::of(&machine(document, model)?);
    let pixel_mm = [0, 1].map(|axis| machine.size_mm[axis] / f64::from(machine.pixels[axis]));
    let layer_mm = checked_layer_mm(document, model)?;
    let &Value::Ref(Some(on)) = document.object(model)?.value(&name("plate"))? else {
        return None;
    };
    let repairs = repairs(plate::slice_step(document, on));
    let frame = evaluator.frames().end(model);
    let [x, y, z] = [
        frame.matrix3.x_axis,
        frame.matrix3.y_axis,
        frame.matrix3.z_axis,
    ];
    let stands = [
        x.dot(x),
        y.dot(y),
        z.dot(z),
        x.dot(y),
        y.dot(z),
        z.dot(x),
        x.z,
        y.z,
        z.z,
        frame.translation.z,
    ]
    .map(|value| (value * 1e6).round() as i64);
    Some(MadeFrom {
        shape,
        stands,
        layer_mm,
        pixel_mm,
        repairs,
    })
}

/// What `work` makes of each of `items` on the workers, in their order; none when stopped.
fn on_workers<T: Sync, R: Send>(
    task: &TaskContext,
    items: &[T],
    work: impl Fn(&T) -> R + Sync,
) -> Option<Vec<R>> {
    let chunks = task
        .map_chunks(items, 1, |_, chunk| {
            chunk.iter().map(&work).collect::<Vec<_>>()
        })
        .ok()?;
    Some(chunks.into_iter().flatten().collect())
}

/// Where the supports of `model` after `step` touch it, on the plate, where `drawn_at` takes its
/// imported coordinates.
fn contacts(
    evaluator: &Evaluator,
    model: ObjectId,
    step: Option<ObjectId>,
    drawn_at: DAffine3,
) -> Vec<DVec3> {
    let Ok(Some(supports)) = evaluator.supports(model, step) else {
        return Vec::new();
    };
    let lift = DVec3::Z * f64::from(supports.set.base.lift_mm);
    let tips = supports.set.tips.iter();
    let tips = tips.map(|tip| drawn_at.transform_point3(tip.spot.at) + lift);
    let walls = supports.set.fins.iter().flat_map(fins::contacts);
    let walls = walls.map(|at| supports.placement.transform_point3(at.as_dvec3()));
    tips.chain(walls).collect()
}

/// Reads the next layers of a model, from the lowest up; none when stopped.
fn read_on(
    climb: &mut Climb,
    cured: Vec<Cured>,
    supports: &Contacts,
    layer_mm: f64,
    task: &TaskContext,
) -> Option<()> {
    // What each layer reaches beyond the one under it, the first of them beyond the last one
    // read.
    let newest = climb.newest();
    let first = climb.taken();
    let numbers: Vec<usize> = (0..cured.len()).collect();
    let beyond = on_workers(task, &numbers, |&number| {
        let below = number.checked_sub(1).map(|under| &cured[under]);
        let height_mm = (f64::from(first) + number as f64 + 0.5) * layer_mm;
        Beyond::of(&cured[number], below.or(newest), supports, height_mm)
    })?;
    for (layer, beyond) in cured.into_iter().zip(beyond) {
        task.check().ok()?;
        climb.push(layer, beyond, layer_mm);
    }
    Some(())
}

/// Draws the layers of `parts`, each a mesh with its placement and skin, on a screen as large as their box,
/// and reads them from the plate up, `contacts` being where supports touch them. The findings are put through `to_imported`. None when a mesh
/// cannot be read or the check is stopped.
fn check(
    parts: Vec<(MeshSource, DAffine3, Option<Arc<Skin>>)>,
    contacts: Vec<DVec3>,
    meshes: &MeshStore,
    made_from: MadeFrom,
    to_imported: DAffine3,
    task: &TaskContext,
) -> Option<Findings> {
    vulcan_prof::scope!(crate::CMD, "checks.run");
    let MadeFrom {
        layer_mm,
        pixel_mm,
        repairs,
        ..
    } = made_from;
    let bodies = parts
        .into_iter()
        .map(|(source, placement, skin)| Some((mesh_of(&source, meshes).ok()?, placement, skin)))
        .collect::<Option<Vec<_>>>()?;
    let around = bodies
        .iter()
        .filter_map(|(mesh, placement, _)| placed_bounds(mesh, placement))
        .reduce(Box3::union);
    let Some(around) = around else {
        return Some(Findings::default());
    };
    // A skin reaches out of the box of its mesh by up to its depth.
    let depth_mm = bodies
        .iter()
        .filter_map(|(.., skin)| Some(f64::from(skin.as_ref()?.settings.depth_mm)))
        .fold(0.0, f64::max);
    let margin = [0, 1].map(|axis| MARGIN_PX + (depth_mm / pixel_mm[axis]).ceil() as u32);
    let pixels = [0, 1].map(|axis| {
        let across = ((around.max[axis] - around.min[axis]) / pixel_mm[axis]).ceil();
        across as u32 + 2 * margin[axis]
    });
    // Takes the plate to the screen, whose corner is at the origin.
    let shift = DVec2::from_array(pixel_mm) * DVec2::from_array(margin.map(f64::from))
        - around.min.truncate();
    let screen = Screen {
        pixels,
        size_mm: [0, 1].map(|axis| f64::from(pixels[axis]) * pixel_mm[axis]),
        mirrored: false,
    };
    // A pixel is lit or dark by its centre: the checks read only which pixels cure.
    let edges = Edges {
        smooth: false,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    // The layers up to the last one whose middle is below the top.
    let layers: Vec<u32> = (0..(around.max.z / layer_mm - 0.5).ceil().max(0.0) as u32).collect();
    let middle_mm = |layer: u32| (f64::from(layer) + 0.5) * layer_mm;
    let heights: Vec<f32> = layers
        .iter()
        .map(|&layer| middle_mm(layer) as f32)
        .collect();
    let solids = bodies
        .into_iter()
        .map(|(mesh, shape, skin)| SolidToCut {
            mesh,
            shape,
            places: vec![PlateSpot { turn: 0.0, shift }],
            skin: skin.map(|skin| skin_to_cut(skin, layer_mm)),
        })
        .collect();
    let plan = CutPlan::new(solids, &heights, task).ok()?;
    // A support holds from its tip's rim as far as the starting rules leave a place from one.
    let on_screen = contacts
        .into_iter()
        .map(|at| (at.truncate() + shift).extend(at.z).to_array())
        .collect();
    let reach_mm = f64::from(widest_reach_mm(overhang_spacing_mm()) + tip_radius_mm());
    let supports = Contacts::new(on_screen, reach_mm, layer_mm);
    let mut climb = Climb::new(pixel_mm, layer_mm);
    let drawn = |layer: u32| {
        let cut = plan.outlines(layer as usize);
        let rings = Rings {
            points: &cut.points,
            ring_ends: &cut.ring_ends,
        };
        draw(&[rings], &screen, &edges)
    };
    let cured = |runs: &LayerRuns| cure(runs, pixels, pixel_mm);
    let mut repairer = (!repairs.is_off()).then(|| Repairer::new(repairs));
    // Only joining and removing read the pieces of a layer.
    let reads_pieces = repairs.speck_mm2 > 0.0 || repairs.join_layers > 0;
    let mended = |ready: Vec<Repaired>| on_workers(task, &ready, |layer| cured(&layer.runs));
    let mut done = 0;
    for batch in layers.chunks(BATCH) {
        let next = match &mut repairer {
            None => on_workers(task, batch, |&layer| cured(&drawn(layer)))?,
            Some(repairer) => {
                let drawn = on_workers(task, batch, |&layer| {
                    let runs = drawn(layer);
                    let pieces = reads_pieces.then(|| cured(&runs));
                    (runs, pieces)
                })?;
                let mut ready = Vec::new();
                for (runs, pieces) in drawn {
                    task.check().ok()?;
                    vulcan_prof::scope!(crate::CMD, "checks.repair");
                    ready.extend(repairer.push(runs, pieces, Vec::new()));
                }
                mended(ready)?
            }
        };
        read_on(&mut climb, next, &supports, layer_mm, task)?;
        done += batch.len();
        task.set_progress(done as f32 / layers.len() as f32);
    }
    if let Some(repairer) = repairer {
        let next = mended(repairer.finish())?;
        read_on(&mut climb, next, &supports, layer_mm, task)?;
    }
    let found = climb.finish();
    let place = |at_mm: [f64; 2], layer: u32| {
        let on_plate = DVec2::from_array(at_mm) - shift;
        to_imported.transform_point3(on_plate.extend(middle_mm(layer)))
    };
    // An extent counts its cells from the top left corner of the screen.
    let corner = DVec3::new(-shift.x, screen.size_mm[1] - shift.y, 0.0);
    let cells_to_imported = to_imported * DAffine3::from_translation(corner);
    let shape = |extent: Extent| IssueShape::new(extent, pixel_mm, layer_mm, cells_to_imported);
    let mut finds = Vec::new();
    for island in found.islands {
        let at = place(island.at_mm, island.layers.start);
        finds.push(Find {
            holds: vec![at],
            kind: IssueKind::Island,
            layer: island.layers.start,
            layers: island.layers,
            at,
            low: at,
            high: at,
            amount: island.area_mm2,
            gap_layers: island.gap_layers,
            over_empty: island.over_empty,
            shape: shape(island.extent),
            boxed: Mutex::default(),
        });
        task.check().ok()?;
    }
    for overhang in found.overhangs {
        let at = place(overhang.at_mm, overhang.layer);
        // One small enough to be folded away in the list takes one support.
        let mut holds = Vec::new();
        if overhang.area_mm2 >= SMALL_MM2 {
            holds = covering(&overhang.extent, pixel_mm, corner.truncate());
        }
        if holds.len() < 2 {
            holds = vec![at];
        } else {
            for hold in &mut holds {
                let layer = hold.z as u32;
                *hold = place([hold.x + shift.x, hold.y + shift.y], layer);
            }
        }
        finds.push(Find {
            holds,
            kind: IssueKind::Overhang,
            layer: overhang.layer,
            layers: overhang.layers,
            at,
            low: at,
            high: at,
            amount: overhang.area_mm2,
            gap_layers: None,
            over_empty: None,
            shape: shape(overhang.extent),
            boxed: Mutex::default(),
        });
        task.check().ok()?;
    }
    for cup in found.cups {
        finds.push(Find {
            holds: Vec::new(),
            kind: IssueKind::Cup,
            layer: cup.layer,
            at: place(cup.at_mm, cup.layer),
            low: place(cup.low_mm, cup.layers.start),
            high: place(cup.high_mm, cup.layers.end - 1),
            layers: cup.layers,
            amount: cup.force_n,
            gap_layers: None,
            over_empty: None,
            shape: shape(cup.extent),
            boxed: Mutex::default(),
        });
        task.check().ok()?;
    }
    for pocket in found.pockets {
        finds.push(Find {
            holds: Vec::new(),
            kind: IssueKind::Trap,
            layer: pocket.layer,
            at: place(pocket.at_mm, pocket.layer),
            low: place(pocket.low_mm, pocket.layers.start),
            high: place(pocket.high_mm, pocket.layers.end - 1),
            layers: pocket.layers,
            amount: pocket.volume_mm3,
            gap_layers: None,
            over_empty: None,
            shape: shape(pocket.extent),
            boxed: Mutex::default(),
        });
        task.check().ok()?;
    }
    Some(Findings {
        finds,
        lit: found.lit,
    })
}

/// Places all over the cells of `extent`, seen from above, as far apart as the overhang rule of
/// the starting rules puts its supports: each its place on the plate, mm, and the lowest layer of
/// the cells there. The cells count from the top left corner `corner` of the screen, on pixels of
/// `pixel_mm` millimetres.
fn covering(extent: &Extent, pixel_mm: [f64; 2], corner: DVec2) -> Vec<DVec3> {
    let cells = extent.cells;
    let [width_mm, depth_mm] = [0, 1].map(|axis| f64::from(cells.px[axis]) * pixel_mm[axis]);
    let boxes: Vec<[Vec2; 2]> = extent
        .runs
        .iter()
        .map(|run| {
            let low = corner + DVec2::new(0.0, -f64::from(run.row + 1) * depth_mm);
            let [x0, x1] = [run.x0, run.x1].map(|x| f64::from(x) * width_mm);
            [
                (low + DVec2::new(x0, 0.0)).as_vec2(),
                (low + DVec2::new(x1, depth_mm)).as_vec2(),
            ]
        })
        .collect();
    spread(&boxes, overhang_spacing_mm(), tip_radius_mm())
        .into_iter()
        .filter_map(|at| {
            let at = at.as_dvec2();
            let x = ((at.x - corner.x) / width_mm) as u32;
            let row = ((corner.y - at.y) / depth_mm) as u32;
            // The runs are sorted by step, lowest first.
            let run = extent
                .runs
                .iter()
                .find(|run| run.row == row && (run.x0..run.x1).contains(&x))?;
            Some(at.extend(f64::from(run.step * cells.layers)))
        })
        .collect()
}

/// Half the width of the tip a new support type starts with, millimetres.
fn tip_radius_mm() -> f32 {
    let fields = fields(Kind::SupportType);
    let mut defs = fields.iter().map(|field| &field.def);
    start_mm(defs.find(|def| def.name == name("tip"))) / 2.0
}

/// How far apart the overhang rule of the starting rules puts its supports, millimetres.
fn overhang_spacing_mm() -> f32 {
    let rules = rule_items();
    let overhangs = rules.iter().find(|rule| rule.id.as_str() == "overhangs");
    start_mm(overhangs.and_then(|rule| rule.params.get(&name("spacing"))))
}

/// The length a new item starts with for the setting `def`, millimetres.
fn start_mm(def: Option<&ParamDef>) -> f32 {
    match def.and_then(|def| def.default.as_ref()) {
        Some(&Value::Number { value, .. }) => value as f32,
        _ => unreachable!("the spacing and the tip of a support start with a length"),
    }
}

/// Adds one problem for each reason for which the Supports step `step` left spots without a
/// support: the step's own warning, with a button that leads to the first such spot.
fn unreached(evaluator: &Evaluator, model: ObjectId, step: ObjectId, found: &mut Vec<Problem>) {
    let Ok(Some(supports)) = evaluator.supports(model, Some(step)) else {
        return;
    };
    let lift = DVec3::Z * f64::from(supports.set.base.lift_mm);
    for warning in evaluator.state(model, step).warnings {
        let key = warning.key().to_string();
        // The warnings of the step that concern spots, by how their keys begin.
        let why = [
            ("ops.no_room", NoStand::NoRoom),
            ("ops.nothing_below", NoStand::NothingBelow),
            ("ops.no_surface", NoStand::NoSurface),
        ]
        .into_iter()
        .find(|(start, _)| key.starts_with(start));
        let first = why.and_then(|(_, why)| {
            let rules = supports.set.rules.iter();
            rules
                .flat_map(|rule| &rule.unreached)
                .find(|spot| spot.why == why)
        });
        if let Some(first) = first {
            let at = evaluator
                .frames()
                .end(model)
                .transform_point3(first.spot.at)
                + lift;
            found.push(problems::unreached_spots(model, step, warning, at));
        }
    }
}
