// SPDX-License-Identifier: AGPL-3.0-only
//! The layers of each supported or hollow model, drawn for the model alone and checked in the
//! background for loose islands, suction cups and trapped resin, and what is wrong with the
//! supports.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{DAffine3, DVec2, DVec3};
use vulcan_geom::outlines::{CutPlan, PlateSpot, SolidToCut};
use vulcan_geom::skin::Skin;
use vulcan_geom::{Box3, placed_bounds};
use vulcan_graph::eval::{Evaluator, MeshSource, ShapeKey, StepState, visible};
use vulcan_graph::scene::{self, HOLES, MODEL, SUPPORTS};
use vulcan_graph::{BodyRole, Document, KindId, ObjectId, Value, built_in_name as name, copies};
use vulcan_io::MeshStore;
use vulcan_profile::{MachineValues, Profile};
use vulcan_resin::checks::{Climb, cure};
use vulcan_resin::raster::{Edges, Rings, Screen, draw};
use vulcan_support::NoStand;
use vulcan_task::{Pool, Queue, Task, TaskContext, TaskEnd};

use crate::engine::Engine;
use crate::mesh_facts::Lookup;
use crate::problems::{self, title};
use crate::slice::{Facts, mesh_of, skin_to_cut};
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
}

/// A piece of a layer that touches nothing below it.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundIsland {
    /// The layer it is on, counted from 0 at the plate.
    pub layer: u32,
    /// A place on the piece, halfway up its layer, in world millimetres.
    pub at: DVec3,
    /// Its cured area, square millimetres.
    pub area_mm2: f64,
}

/// A hollow open to the film below and closed above, which pulls like a suction cup.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundCup {
    /// The layer where it pulls hardest, counted from 0 at the plate.
    pub layer: u32,
    /// The middle of the hollow, halfway up that layer, in world millimetres.
    pub at: DVec3,
    /// A full vacuum over the hollow on that layer, newtons.
    pub force_n: f64,
}

/// Resin closed in on every side, which cannot run out.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundPocket {
    /// Its lowest layer, counted from 0 at the plate.
    pub layer: u32,
    /// A place inside it, halfway up that layer, in world millimetres.
    pub at: DVec3,
    /// The resin it holds, cubic millimetres.
    pub volume_mm3: f64,
}

/// What the layers of one model hold.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelChecks {
    /// Whether the findings are those of the model as it is.
    pub state: CheckState,
    /// Whether the model has supports: only then are islands looked for.
    pub supported: bool,
    /// The loose islands of a supported model, from the lowest layer up. While checking: those
    /// found last.
    pub islands: Vec<FoundIsland>,
    /// The suction cups, however hard they pull. While checking: those found last.
    pub cups: Vec<FoundCup>,
    /// The pockets of trapped resin. While checking: those found last.
    pub pockets: Vec<FoundPocket>,
}

/// The findings in the model's imported coordinates, which a move on the plate leaves as they are.
#[derive(Debug, Default)]
struct Findings {
    islands: Vec<FoundIsland>,
    cups: Vec<FoundCup>,
    pockets: Vec<FoundPocket>,
}

/// What the pixels of a check depend on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct MadeFrom {
    shape: ShapeKey,
    layer_mm: f64,
    pixel_mm: [f64; 2],
    /// Whether the model has supports: only then are islands looked for.
    supported: bool,
}

/// One model that has supports or a hollow.
struct Held {
    /// Whether it has supports.
    supported: bool,
    /// Whether it has a hollow, as far as was last known.
    hollow: bool,
    /// Whether its plate has no printer.
    no_printer: bool,
    /// What its check is to be made from; none while it is not to be checked.
    wanted: Option<MadeFrom>,
    /// What the last check that ended was made from.
    made_from: Option<MadeFrom>,
    found: Arc<Findings>,
    /// Whether the last check that ended gave no findings.
    failed: bool,
    /// The findings as they are handed out.
    shown: Arc<ModelChecks>,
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

/// The checks of the supported and hollow models of the open project, one model checked after
/// another.
#[derive(Default)]
pub(crate) struct Checks {
    models: BTreeMap<ObjectId, Held>,
    running: Option<Running>,
}

impl Engine {
    /// What the layers of `model` hold; none for a tool and for a model without supports and
    /// without a hollow.
    pub fn checks(&self, model: ObjectId) -> Option<Arc<ModelChecks>> {
        self.checks
            .models
            .get(&model)
            .map(|held| Arc::clone(&held.shown))
    }
}

impl Checks {
    /// Forgets every model and stops the check under way.
    pub(crate) fn clear(&mut self) {
        *self = Checks::default();
    }

    /// Takes in a changed document or new results of steps: which models are to be checked and
    /// from what, stopping a check that no longer fits.
    pub(crate) fn refresh(
        &mut self,
        sources: &Sources<'_>,
        tools: &BTreeSet<ObjectId>,
        facts: Facts<'_>,
    ) {
        let Sources {
            document,
            evaluator,
            ..
        } = *sources;
        let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
        let mut before = std::mem::take(&mut self.models);
        for model in document.objects_of_kind(&kind) {
            let id = model.id();
            if tools.contains(&id) {
                continue;
            }
            let supported = !supports_steps(document, id).is_empty();
            // None while that is still being worked out: then what was held stays.
            let hollow = hollow(evaluator, id, facts);
            let kept = hollow.is_none() && before.contains_key(&id);
            if !(supported || hollow == Some(true) || kept) {
                continue;
            }
            let mut held = before.remove(&id).unwrap_or_else(|| Held {
                supported,
                hollow: false,
                no_printer: false,
                wanted: None,
                made_from: None,
                found: Arc::default(),
                failed: false,
                shown: Arc::new(ModelChecks {
                    state: CheckState::Checking { progress: 0.0 },
                    supported,
                    islands: Vec::new(),
                    cups: Vec::new(),
                    pockets: Vec::new(),
                }),
            });
            held.supported = supported;
            held.hollow = hollow.unwrap_or(held.hollow);
            held.wanted = wanted(document, evaluator, id, supported);
            held.no_printer = machine(document, id).is_none();
            // Without a printer no finding holds, and the next one has every model checked anew.
            if held.no_printer {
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
        self.publish(evaluator);
    }

    /// Takes in an ended check and starts the next. True when what is handed out has changed.
    pub(crate) fn poll(&mut self, sources: &Sources<'_>) -> bool {
        if let Some(mut running) = self.running.take() {
            match running.task.try_take() {
                None => self.running = Some(running),
                Some(end) => {
                    if let Some(held) = self.models.get_mut(&running.model) {
                        // A check that failed is not tried again from the same things.
                        held.made_from = Some(running.made_from);
                        held.failed = true;
                        if let TaskEnd::Done(Some(found)) = end {
                            held.found = Arc::new(found);
                            held.failed = false;
                        }
                    }
                    self.start(sources);
                }
            }
        }
        self.publish(sources.evaluator)
    }

    /// Starts the check of the first model that is due and whose steps are ready, when none is
    /// under way.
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
        for (&model, held) in &self.models {
            let Some(made_from) = held.wanted.filter(|&wanted| held.made_from != Some(wanted))
            else {
                continue;
            };
            let steps = scene::steps_of(document, model);
            let ready = steps.iter().all(|&step| {
                matches!(
                    evaluator.state(model, step).state,
                    StepState::Ready | StepState::Off
                )
            });
            // The own Place only says where the model stands on the plate.
            let own = copies::own_place(document, model).filter(|&own| moves(document, own));
            let last = steps.iter().rev().copied().find(|&step| Some(step) != own);
            let Some(Ok(parts)) = last
                .filter(|_| ready)
                .map(|last| evaluator.parts(model, Some(last)))
            else {
                continue;
            };
            let frames = evaluator.frames();
            let drawn_at = own.map_or_else(|| frames.end(model), |own| frames.before(model, own));
            let to_imported = drawn_at.inverse();
            let meshes = Arc::clone(meshes);
            let task = pool.submit(Queue::Background, "engine.checks", move |task| {
                let parts = parts
                    .into_iter()
                    .map(|part| (part.mesh, part.placement, part.skin));
                check(parts.collect(), &meshes, made_from, to_imported, task)
            });
            self.running = Some(Running {
                model,
                made_from,
                task,
            });
            return;
        }
    }

    /// Renews what is handed out where it differs: the findings where the model now stands.
    fn publish(&mut self, evaluator: &Evaluator) -> bool {
        let mut changed = false;
        for (&model, held) in &mut self.models {
            let state = if held.no_printer {
                CheckState::NoPrinter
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
            let to_world = evaluator.frames().end(model);
            let now = ModelChecks {
                state,
                supported: held.supported,
                islands: held
                    .found
                    .islands
                    .iter()
                    .filter(|_| held.supported)
                    .map(|island| FoundIsland {
                        at: to_world.transform_point3(island.at),
                        ..island.clone()
                    })
                    .collect(),
                cups: held
                    .found
                    .cups
                    .iter()
                    .map(|cup| FoundCup {
                        at: to_world.transform_point3(cup.at),
                        ..cup.clone()
                    })
                    .collect(),
                pockets: held
                    .found
                    .pockets
                    .iter()
                    .map(|pocket| FoundPocket {
                        at: to_world.transform_point3(pocket.at),
                        ..pocket.clone()
                    })
                    .collect(),
            };
            if *held.shown != now {
                held.shown = Arc::new(now);
                changed = true;
            }
        }
        changed
    }

    /// What is wrong with the visible models that are checked: their islands, their cups over
    /// the limit of the machine, their trapped resin and the spots their Supports steps could not
    /// reach. A support type in use whose tip is too thin for the printer is named once.
    pub(crate) fn problems(&self, document: &Document, evaluator: &Evaluator) -> Vec<Problem> {
        let mut found = Vec::new();
        // Each thin type by its name and the smallest tip, with the first model it stands on.
        let mut thin = BTreeMap::new();
        for (&model, held) in &self.models {
            let Some(object) = document.object(model).filter(|_| visible(document, model)) else {
                continue;
            };
            let title = title(object);
            if held.shown.state == CheckState::Failed {
                found.push(problems::unchecked(model, &title));
            }
            if let Some(first) = held.shown.islands.first() {
                let count = held.shown.islands.len();
                found.push(problems::loose_spots(model, &title, count, first.at));
            }
            let limit_n = machine(document, model).and_then(|profile| {
                match profile.values.get(&name("cup_limit")) {
                    Some(&Value::Number { value, .. }) => Some(value),
                    _ => None,
                }
            });
            if let Some(limit_n) = limit_n {
                for cup in held.shown.cups.iter().filter(|cup| cup.force_n > limit_n) {
                    found.push(problems::cup_pulls(model, &title, cup.layer, cup.force_n));
                }
            }
            let drilled = scene::steps_of(document, model).into_iter().any(|step| {
                document.object(step).is_some_and(|step| {
                    step.kind().to_string() == HOLES
                        && step.value(&name("on")) != Some(&Value::Bool(false))
                })
            });
            for pocket in &held.shown.pockets {
                // A hollow that still holds resin needs one more hole.
                let drill = !drilled || held.hollow;
                found.push(problems::trapped(
                    model,
                    pocket.volume_mm3,
                    pocket.at,
                    drill,
                ));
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

/// Whether `model` has a hollow: a cavity, a face on the wall of one, or a part with a shell that
/// faces inwards inside it. None while that is not known.
fn hollow(evaluator: &Evaluator, model: ObjectId, facts: Facts<'_>) -> Option<bool> {
    let mut known = true;
    for part in evaluator.parts(model, None).ok()? {
        match part.role {
            BodyRole::Cavity => return Some(true),
            BodyRole::Support => continue,
            BodyRole::Part | BodyRole::Infill => {}
        }
        match facts(&part.mesh) {
            Lookup::Known(_, facts)
                if facts.inside || (part.role == BodyRole::Part && facts.cavities > 0) =>
            {
                return Some(true);
            }
            Lookup::Known(..) | Lookup::Failed => {}
            Lookup::Working => known = false,
        }
    }
    known.then_some(false)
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

/// What the check of `model` is to be made from: none for a hidden model, one that can have no
/// result and one on a plate without a machine.
fn wanted(
    document: &Document,
    evaluator: &Evaluator,
    model: ObjectId,
    supported: bool,
) -> Option<MadeFrom> {
    if !visible(document, model) {
        return None;
    }
    let shape = evaluator.shape_key(model)?;
    let machine = MachineValues::of(&machine(document, model)?);
    let pixel_mm = [0, 1].map(|axis| machine.size_mm[axis] / f64::from(machine.pixels[axis]));
    let &Value::Ref(Some(on)) = document.object(model)?.value(&name("plate"))? else {
        return None;
    };
    let of_plate = plate::print_settings(document, on)
        .map(|print| print.layer_mm)
        .filter(|&layer_mm| layer_mm > 0.0);
    let layer_mm = of_plate.or_else(|| {
        let step = *supports_steps(document, model).last()?;
        match document.object(step)?.value(&name("layer"))? {
            &Value::Number { value, .. } => Some(value),
            _ => None,
        }
    })?;
    Some(MadeFrom {
        shape,
        layer_mm,
        pixel_mm,
        supported,
    })
}

/// Draws the layers of `parts`, each a mesh with its placement and skin, on a screen as large as their box,
/// and reads them from the plate up. The findings are put through `to_imported`. None when a mesh
/// cannot be read or the check is stopped.
fn check(
    parts: Vec<(MeshSource, DAffine3, Option<Arc<Skin>>)>,
    meshes: &MeshStore,
    made_from: MadeFrom,
    to_imported: DAffine3,
    task: &TaskContext,
) -> Option<Findings> {
    vulcan_prof::scope!(crate::CMD, "checks.run");
    let MadeFrom {
        layer_mm,
        pixel_mm,
        supported,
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
    let mut climb = Climb::new();
    let mut done = 0;
    for batch in layers.chunks(BATCH) {
        let cured = task
            .map_chunks(batch, 1, |_, chunk| {
                chunk
                    .iter()
                    .map(|&layer| {
                        let cut = plan.outlines(layer as usize);
                        let rings = Rings {
                            points: &cut.points,
                            ring_ends: &cut.ring_ends,
                        };
                        cure(&draw(&[rings], &screen, &edges), pixels, pixel_mm)
                    })
                    .collect::<Vec<_>>()
            })
            .ok()?;
        for layer in cured.into_iter().flatten() {
            task.check().ok()?;
            climb.push(layer, layer_mm);
        }
        done += batch.len();
        task.set_progress(done as f32 / layers.len() as f32);
    }
    let found = climb.finish();
    let place = |at_mm: [f64; 2], layer: u32| {
        let on_plate = DVec2::from_array(at_mm) - shift;
        to_imported.transform_point3(on_plate.extend(middle_mm(layer)))
    };
    Some(Findings {
        islands: found
            .islands
            .iter()
            .filter(|_| supported)
            .map(|island| FoundIsland {
                layer: island.layer,
                at: place(island.at_mm, island.layer),
                area_mm2: island.area_mm2,
            })
            .collect(),
        cups: found
            .cups
            .iter()
            .map(|cup| FoundCup {
                layer: cup.layer,
                at: place(cup.at_mm, cup.layer),
                force_n: cup.force_n,
            })
            .collect(),
        pockets: found
            .pockets
            .iter()
            .map(|pocket| FoundPocket {
                layer: pocket.layer,
                at: place(pocket.at_mm, pocket.layer),
                volume_mm3: pocket.volume_mm3,
            })
            .collect(),
    })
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
