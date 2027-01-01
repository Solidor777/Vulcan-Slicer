// SPDX-License-Identifier: AGPL-3.0-only
//! What a plate holds for slicing: the bodies, whether they can be sliced, and the key that tells
//! whether a slice still fits them.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use glam::{DAffine3, DMat3, DVec3};
use vulcan_geom::outlines::{CutPlan, PlateSpot, SkinToCut, SolidToCut};
use vulcan_geom::skin::Skin;
use vulcan_geom::{Box3, Mesh, MeshHash};
use vulcan_graph::eval::{Evaluator, MeshSource, ShapeKey, StepState, visible};
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::{
    BodyPart, BodyRole, Document, KindId, Message, Object, ObjectId, ParamName, Value,
    built_in_name as name,
};
use vulcan_io::{MeshIoError, MeshStore};
use vulcan_profile::MachineValues;
use vulcan_resin::print::{Exposures, FileKind, PrintSettings, TimesWay, narrowed, plan_times};
use vulcan_resin::raster::{Edges, Screen};
use vulcan_resin::repair::RepairSettings;
use vulcan_task::{Cancelled, TaskContext};

use super::{
    ADDED, ANTI_ALIASING, BROKEN, BUSY, CHANGED, ExposureOf, FILL_IN, HIDDEN, LAYER_HEIGHT,
    LAYER_RANGE, MACHINE, MISSING, MOVED, NO_LAYER_HEIGHT, NO_MACHINE, NO_RESIN, NOTHING, OUTSIDE,
    REMOVED, REPAIRS, RESIN, Refusal, SHOW, TIMES, TOOL, UNREADABLE,
};
use crate::balance::stands_on;
use crate::mesh_facts::Lookup;
use crate::problems::{ARRANGE, Side, Stray, button, message, named, run_on, title};
use crate::shapes::{SUPPORT_COLOUR, model_colour};
use crate::{FixAct, plate};

/// How far a body may reach over a side of the build volume and still count as inside it,
/// millimetres: more than the rounding of a placement, far less than a pixel.
const SLACK_MM: f64 = 1e-3;

/// How close two placements are to count as the same but for a turn about the vertical and a
/// shift.
const SAME: f64 = 1e-9;

/// The cuts of one layer when smoothing between layers.
const SMOOTH_CUTS: u32 = 4;

/// A body with its placement and colour.
#[derive(Debug, Clone)]
pub(super) struct Body {
    pub(super) mesh: MeshSource,
    /// Tells the mesh from every other.
    hash: MeshHash,
    pub(super) placement: DAffine3,
    pub(super) colour: [f32; 3],
    skin: Option<Arc<Skin>>,
    role: BodyRole,
    model: ObjectId,
}

/// The skin as the outlines are cut where layers are `layer_mm` high: a first layer that is to
/// have none ends at that height.
pub(crate) fn skin_to_cut(skin: Arc<Skin>, layer_mm: f64) -> SkinToCut {
    let smooth_below_mm = smooth_below_mm(&skin, layer_mm);
    SkinToCut {
        skin,
        smooth_below_mm,
    }
}

/// The height under which `skin` pushes nothing where layers are `layer_mm` high, millimetres.
pub(crate) fn smooth_below_mm(skin: &Skin, layer_mm: f64) -> f32 {
    if skin.settings.first_layer {
        0.0
    } else {
        layer_mm as f32
    }
}

/// The mesh of `source`, read from `meshes` when it is not in memory: slow, so on a worker.
pub(crate) fn mesh_of(source: &MeshSource, meshes: &MeshStore) -> Result<Arc<Mesh>, MeshIoError> {
    match source {
        MeshSource::Held(mesh) => Ok(Arc::clone(mesh)),
        &MeshSource::Stored(hash) => meshes.get(hash),
    }
}

/// The first step of `model` that has no result because it failed or is of an unknown kind.
pub(crate) fn failed_step(
    document: &Document,
    evaluator: &Evaluator,
    model: ObjectId,
) -> Option<ObjectId> {
    scene::steps_of(document, model).into_iter().find(|&step| {
        matches!(
            evaluator.state(model, step).state,
            StepState::Failed(_) | StepState::Unknown
        )
    })
}

/// Whether a model with the box `bounds` stands wholly beside the plate of the build volume of
/// `volume` millimetres. Such a model does not print.
pub(crate) fn beside_plate(bounds: Box3, volume: DVec3) -> bool {
    bounds.max.x <= 0.0
        || bounds.max.y <= 0.0
        || bounds.min.x >= volume.x
        || bounds.min.y >= volume.y
}

/// Everything the layers of a slice depend on.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SliceKey {
    /// None until the plate has a machine and a resin.
    cut: Option<Cut>,
    /// The kind of print file the layers are coded for; none where `cut` is.
    file: Option<FileKind>,
    /// The fixes made to the drawn layers.
    pub(super) repairs: RepairSettings,
    models: Vec<ModelKey>,
    /// For each solid, the time of each of its places, by its place among the times the parts
    /// get; empty where all parts get one time.
    pub(super) ranks: Vec<Vec<u8>>,
    /// The greys the parts of each time are drawn in; empty unless less time is drawn darker and
    /// the parts get more than one time.
    shades: Vec<u8>,
    /// The lowest layer of the file that has more than one time; 0 where `ranks` is empty.
    pub(super) split_from: u32,
}

/// The fixes that the Slice step `step` makes to the layers; none without the step.
pub(crate) fn repairs(step: Option<&Object>) -> RepairSettings {
    let value = |setting: &str| step?.value(&name(setting));
    RepairSettings {
        speck_mm2: match value("remove_specks") {
            Some(&Value::Number { value, .. }) => value,
            _ => 0.0,
        },
        join_layers: match value("join_gaps") {
            Some(&Value::Int(layers)) => layers as u32,
            _ => 0,
        },
        skip_empty: value("skip_empty") == Some(&Value::Bool(true)),
    }
}

/// The settings the pixels depend on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cut {
    screen: Screen,
    height_mm: f64,
    layer_mm: f64,
    edges: Edges,
    smooth_between_layers: bool,
}

/// One model of a slice.
#[derive(Debug, Clone, PartialEq)]
struct ModelKey {
    model: ObjectId,
    shape: Option<ShapeKey>,
    frame: DAffine3,
}

/// A plate that can be sliced.
pub(super) struct Prepared {
    pub(super) key: SliceKey,
    solids: Vec<Solid>,
    meshes: Arc<MeshStore>,
    /// Made by the first who cuts the plate.
    plan: Mutex<Option<Arc<CutPlan>>>,
    /// For each solid, the model of each of its places.
    pub(super) owners: Vec<Vec<ObjectId>>,
    /// For each solid, whether each of its places is a support.
    pub(super) supports: Vec<Vec<bool>>,
    /// The exposures of the later pictures, as the plate was made ready.
    pub(super) exposures: Exposures,
    /// For each model, the one it stands on the plate with.
    pub(super) stands_on: BTreeMap<ObjectId, ObjectId>,
    pub(super) screen: Screen,
    pub(super) edges: Edges,
    /// The kind of print file the layers are coded for.
    pub(super) file: FileKind,
    /// How many cuts make one layer.
    pub(super) cuts: u32,
    pub(super) layer_mm: f64,
    pub(super) layers: u32,
}

/// One mesh to cut, with its shape and where it stands.
#[derive(Debug)]
struct Solid {
    mesh: MeshSource,
    hash: MeshHash,
    shape: DAffine3,
    places: Vec<PlateSpot>,
    skin: Option<Arc<Skin>>,
}

/// Why there is no cutting plan.
#[derive(Debug)]
pub(super) enum Unplanned {
    Stopped,
    Unreadable(MeshIoError),
}

impl From<Cancelled> for Unplanned {
    fn from(_: Cancelled) -> Unplanned {
        Unplanned::Stopped
    }
}

impl Prepared {
    /// The cutting plan. It is made once, on the worker that asks first; others wait for it.
    pub(super) fn plan(&self, task: &TaskContext) -> Result<Arc<CutPlan>, Unplanned> {
        let mut plan = self.plan.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(plan) = &*plan {
            return Ok(Arc::clone(plan));
        }
        let solids = self
            .solids
            .iter()
            .map(|solid| {
                Ok(SolidToCut {
                    mesh: mesh_of(&solid.mesh, &self.meshes)?,
                    shape: solid.shape,
                    places: solid.places.clone(),
                    skin: solid
                        .skin
                        .as_ref()
                        .map(|skin| skin_to_cut(Arc::clone(skin), self.layer_mm)),
                })
            })
            .collect::<Result<Vec<_>, MeshIoError>>()
            .map_err(Unplanned::Unreadable)?;
        let made = Arc::new(CutPlan::new(solids, &self.heights(), task)?);
        *plan = Some(Arc::clone(&made));
        Ok(made)
    }

    /// The heights of all cuts, millimetres, rising: those of each layer spread evenly over it.
    fn heights(&self) -> Vec<f32> {
        (0..self.layers * self.cuts)
            .map(|cut| {
                let at = (f64::from(cut) + 0.5) / f64::from(self.cuts);
                (at * self.layer_mm) as f32
            })
            .collect()
    }
}

/// What one plate holds now.
pub(super) struct Input {
    pub(super) key: SliceKey,
    /// The times the parts on the plate get.
    pub(super) times: Times,
    /// What the print file states, with the values in use now and the times of the parts.
    pub(super) print: Option<PrintSettings>,
    /// The ending of the print files of the plate's machine.
    pub(super) ending: Option<String>,
    /// Whether print files for that machine have been compared with those of its maker's program.
    pub(super) tried: bool,
    /// The hardest pull of a layer that the machine of the plate is to see, newtons.
    pub(super) peel_limit_n: Option<f64>,
    /// What a litre of the resin in use costs; none without a price.
    pub(super) price_per_litre: Option<f64>,
    pub(super) ready: Result<Arc<Prepared>, Box<Refusal>>,
    /// A model with a step that failed.
    pub(super) broken: Option<Refusal>,
    /// A needed value of the resin that is not filled in.
    pub(super) incomplete: Option<Refusal>,
    /// The visible models wholly beside the plate.
    pub(super) beside: BTreeSet<ObjectId>,
    /// The visible models that stand where they cannot be printed, with their names.
    pub(super) strays: Vec<(ObjectId, String, Stray)>,
    hidden: BTreeSet<ObjectId>,
    /// The visible models that shape another one.
    tools: BTreeSet<ObjectId>,
    /// The visible models whose box is not known yet, or whose step failed.
    unplaced: BTreeSet<ObjectId>,
    /// The visible models whose shape is still being worked out.
    waiting: BTreeSet<ObjectId>,
    /// The name of each model that was found on the plate.
    pub(super) names: BTreeMap<ObjectId, String>,
    /// The bodies to be sliced.
    pub(super) bodies: Vec<Body>,
    pub(super) plate_mm: DVec3,
}

/// The models of a plate, as they are found.
#[derive(Default)]
struct Found {
    keys: Vec<ModelKey>,
    names: BTreeMap<ObjectId, String>,
    bodies: Vec<Body>,
    stands_on: BTreeMap<ObjectId, ObjectId>,
    unplaced: BTreeSet<ObjectId>,
    waiting: BTreeSet<ObjectId>,
    top_mm: f64,
    broken: Option<Refusal>,
    unreadable: Option<Refusal>,
    busy: Option<Refusal>,
    outside: Option<Refusal>,
    beside: BTreeSet<ObjectId>,
    strays: Vec<(ObjectId, String, Stray)>,
    hidden: BTreeSet<ObjectId>,
    tools: BTreeSet<ObjectId>,
}

/// Where the facts of a mesh stand.
pub(crate) type Facts<'a> = &'a dyn Fn(&MeshSource) -> Lookup;

/// Reads what `plate` holds.
pub(super) fn read(
    document: &Document,
    evaluator: &Evaluator,
    plate: ObjectId,
    facts: Facts<'_>,
    meshes: &Arc<MeshStore>,
    tools: &BTreeSet<ObjectId>,
) -> Input {
    vulcan_prof::scope!(crate::CMD, "slice.read");
    let mut print = plate::print_settings(document, plate);
    let profile = plate::machine(document, plate);
    let peel_limit_n =
        profile
            .as_ref()
            .and_then(|profile| match profile.values.get(&name("peel_limit")) {
                Some(&Value::Number { value, .. }) => Some(value),
                _ => None,
            });
    let price = plate::slice_step(document, plate).and_then(|step| step.value(&name("price")));
    let price_per_litre = match price {
        Some(&Value::Number { value, .. }) => (value > 0.0).then_some(value),
        _ => None,
    };
    let machine = profile.as_ref().map(MachineValues::of);
    let tried = profile.as_ref().is_some_and(plate::tried);
    let volume = machine.as_ref().map(|machine| machine.size_mm);
    let ending = machine.as_ref().map(|machine| machine.file_ending.clone());
    let found = find(document, evaluator, plate, volume, facts, tools);
    let half_grey = plate::slice_step(document, plate).and_then(plate::half_grey);
    // A plate with print settings has a Slice step, which names the grey.
    let times = print
        .as_mut()
        .zip(half_grey)
        .map_or_else(Times::default, |(print, half_grey)| {
            give_times(document, &found.bodies, print, half_grey)
        });
    let tried = tried
        && print
            .as_ref()
            .is_none_or(|print| print.exposures.later_pictures() == 0);
    let solids = solids(&found.bodies, &times.ranks);
    let several = times.ranks.iter().any(|&rank| rank > 0);
    let key = SliceKey {
        cut: print.as_ref().map(|print| Cut {
            screen: print.screen,
            height_mm: print.build_height_mm,
            layer_mm: print.layer_mm,
            edges: narrowed(print).settings.edges,
            smooth_between_layers: print.smooth_between_layers,
        }),
        file: print.as_ref().map(|print| print.file.clone()),
        repairs: repairs(plate::slice_step(document, plate)),
        models: found.keys.clone(),
        ranks: if several {
            solids.ranks.clone()
        } else {
            Vec::new()
        },
        shades: print
            .as_ref()
            .filter(|_| several)
            .map_or_else(Vec::new, |print| print.exposures.shades.clone()),
        split_from: print
            .as_ref()
            .filter(|_| several)
            .map_or(0, |print| narrowed(print).settings.first_full_layer()),
    };
    let incomplete = incomplete(document, plate);
    let layer_range_mm = machine.map(|machine| machine.layer_mm);
    let ready = prepare(
        &key,
        print.as_ref(),
        layer_range_mm,
        &found,
        solids,
        plate,
        meshes,
    );
    Input {
        key,
        times,
        print,
        ending,
        tried,
        peel_limit_n,
        price_per_litre,
        ready,
        broken: found.broken,
        incomplete,
        beside: found.beside,
        strays: found.strays,
        hidden: found.hidden,
        tools: found.tools,
        unplaced: found.unplaced,
        waiting: found.waiting,
        names: found.names,
        bodies: found.bodies,
        plate_mm: volume.unwrap_or(DVec3::ZERO),
    }
}

/// The models that stand on `plate`, hidden ones and tools among them.
pub(crate) fn plate_models(document: &Document, plate: ObjectId) -> impl Iterator<Item = &Object> {
    let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    // Looked up by id, as what the search gives lasts only as long as `kind`.
    let ids: Vec<ObjectId> = document
        .objects_of_kind(&kind)
        .filter(|model| model.value(&name("plate")) == Some(&Value::Ref(Some(plate))))
        .map(|model| model.id())
        .collect();
    ids.into_iter().filter_map(|id| document.object(id))
}

/// The time `model` has of its own, seconds.
pub(crate) fn own_time_s(model: &Object) -> Option<f64> {
    match model.value(&name("exposure")) {
        Some(&Value::Number { value, .. }) if value > 0.0 => Some(value),
        _ => None,
    }
}

/// How often a layer is cut.
pub(crate) fn cuts_of(print: &PrintSettings) -> u32 {
    if print.smooth_between_layers {
        SMOOTH_CUTS
    } else {
        1
    }
}

/// The layers of `layer_mm` millimetres, each cut `cuts` times, that have a cut in what reaches
/// from `bottom_mm` to `top_mm` above the plate.
pub(crate) fn layers_of(bottom_mm: f64, top_mm: f64, layer_mm: f64, cuts: u32) -> Range<u32> {
    let half_cut = 0.5 / f64::from(cuts);
    let first = (bottom_mm / layer_mm - 1.0 + half_cut).floor() + 1.0;
    let end = (top_mm / layer_mm - half_cut).ceil();
    first.max(0.0) as u32..end.max(0.0) as u32
}

/// The models of `plate`, checked against the build volume of `volume` millimetres.
fn find(
    document: &Document,
    evaluator: &Evaluator,
    plate: ObjectId,
    volume: Option<DVec3>,
    facts: Facts<'_>,
    tools: &BTreeSet<ObjectId>,
) -> Found {
    vulcan_prof::scope!(crate::CMD, "slice.check");
    let mut found = Found::default();
    for model in plate_models(document, plate) {
        let id = model.id();
        if !visible(document, id) {
            found.hidden.insert(id);
            continue;
        }
        if tools.contains(&id) {
            found.tools.insert(id);
            continue;
        }
        let text = |setting: &str| match model.value(&name(setting)) {
            Some(Value::Text(text)) => text.clone(),
            _ => String::new(),
        };
        let title = title(model);
        let failed = failed_step(document, evaluator, id);
        let parts = match failed {
            Some(_) => None,
            None => evaluator.parts(id, None).ok(),
        };
        let mut own = Vec::new();
        let mut bounds: Option<Box3> = None;
        let mut unread = false;
        let mut unreadable = false;
        if let Some(parts) = &parts {
            let colour = model_colour(&text("colour"));
            for BodyPart {
                mesh,
                placement,
                role,
                skin,
            } in parts
            {
                let (hash, facts) = match facts(mesh) {
                    Lookup::Known(hash, facts) => (hash, facts),
                    Lookup::Working => {
                        unread = true;
                        continue;
                    }
                    Lookup::Failed => {
                        unreadable = true;
                        continue;
                    }
                };
                let Some(placed) = facts.hull.bounds(placement) else {
                    continue;
                };
                bounds = Some(bounds.map_or(placed, |bounds| bounds.union(placed)));
                own.push(Body {
                    mesh: mesh.clone(),
                    hash,
                    placement: *placement,
                    skin: skin.clone(),
                    role: *role,
                    model: id,
                    colour: match role {
                        BodyRole::Part | BodyRole::Cavity | BodyRole::Infill => colour,
                        BodyRole::Support => SUPPORT_COLOUR,
                    },
                });
            }
        }
        // A box around only some of the bodies says nothing about the model.
        if unread || unreadable {
            bounds = None;
        }
        // A model that cannot be read stays a difference: nothing will place it later.
        if bounds.is_none() && !unreadable {
            found.unplaced.insert(id);
        }
        if let (Some(bounds), Some(volume)) = (bounds, volume) {
            if beside_plate(bounds, volume) {
                found.beside.insert(id);
                found.strays.push((id, title, Stray::Beside));
                continue;
            }
            let strays = strays(bounds, volume);
            let outside = strays.iter().any(Option::is_some);
            for stray in strays.into_iter().flatten() {
                found.strays.push((id, title.clone(), stray));
            }
            if outside {
                found.outside.get_or_insert_with(|| Refusal {
                    why: named(OUTSIDE, &title),
                    fix: Some(run_on(ARRANGE, "plate.arrange", plate)),
                });
            }
        }
        found.names.insert(id, title.clone());
        if let Some(step) = failed {
            found.broken.get_or_insert_with(|| Refusal {
                why: named(BROKEN, &title),
                fix: Some(button(
                    SHOW,
                    FixAct::Select {
                        model: id,
                        step: Some(step),
                    },
                )),
            });
        } else if unreadable {
            found.unreadable.get_or_insert_with(|| Refusal {
                why: named(UNREADABLE, &title),
                fix: None,
            });
        } else if parts.is_none() || unread {
            found.waiting.insert(id);
            found.busy.get_or_insert_with(|| Refusal {
                why: named(BUSY, &title),
                fix: None,
            });
        }
        if let Some(bounds) = bounds {
            found.top_mm = found.top_mm.max(bounds.max.z);
        }
        found.stands_on.insert(id, stands_on(document, id));
        found.bodies.extend(own);
        found.keys.push(ModelKey {
            model: id,
            shape: evaluator.shape_key(id),
            frame: evaluator.frames().end(id),
        });
    }
    found
}

/// How a model on the plate with the box `bounds` reaches out of the build volume of `volume`
/// millimetres: below the plate, and over the side it reaches furthest over.
pub(crate) fn strays(bounds: Box3, volume: DVec3) -> [Option<Stray>; 2] {
    let below = (-bounds.min.z > SLACK_MM).then_some(Stray::Below(-bounds.min.z));
    let past = [
        (Side::Left, -bounds.min.x),
        (Side::Right, bounds.max.x - volume.x),
        (Side::Front, -bounds.min.y),
        (Side::Back, bounds.max.y - volume.y),
        (Side::Top, bounds.max.z - volume.z),
    ]
    .into_iter()
    .max_by(|a, b| a.1.total_cmp(&b.1))
    .filter(|&(_, distance)| distance > SLACK_MM)
    .map(|(side, distance)| Stray::Past(side, distance));
    [below, past]
}

/// The plate made ready to be cut, or why it cannot be.
fn prepare(
    key: &SliceKey,
    print: Option<&PrintSettings>,
    layer_range_mm: Option<[f64; 2]>,
    found: &Found,
    solids: Solids,
    plate: ObjectId,
    meshes: &Arc<MeshStore>,
) -> Result<Arc<Prepared>, Box<Refusal>> {
    let refused = |why| Box::new(Refusal { why, fix: None });
    if key.models.is_empty() {
        return Err(refused(message(NOTHING)));
    }
    // Only a plate with a machine has a range of layer heights.
    if layer_range_mm.is_none() {
        return Err(refused(message(NO_MACHINE)));
    }
    let Some(print) = print else {
        return Err(refused(message(NO_RESIN)));
    };
    let first = [
        &found.broken,
        &found.unreadable,
        &found.busy,
        &found.outside,
    ]
    .into_iter()
    .flatten()
    .next();
    if let Some(refusal) = first {
        return Err(Box::new(refusal.clone()));
    }
    if print.layer_mm <= 0.0 {
        return Err(Box::new(Refusal {
            why: message(NO_LAYER_HEIGHT).with_arg(name("resin"), Value::Text(print.resin.clone())),
            fix: Some(fill_in("layer_height")),
        }));
    }
    if let Some([thinnest, thickest]) = layer_range_mm
        && !(thinnest - SLACK_MM..=thickest + SLACK_MM).contains(&print.layer_mm)
    {
        let number = |value: f64| Value::Text(value.to_string());
        let why = message(LAYER_RANGE)
            .with_arg(name("height"), number(print.layer_mm))
            .with_arg(name("min"), number(thinnest))
            .with_arg(name("max"), number(thickest));
        return Err(Box::new(Refusal {
            why,
            fix: Some(fill_in("layer_height")),
        }));
    }
    let cuts = cuts_of(print);
    // The layers up to the last one whose lowest cut is below the top.
    let layers = layers_of(0.0, found.top_mm, print.layer_mm, cuts).end;
    if layers == 0 {
        return Err(Box::new(Refusal {
            why: message(NOTHING),
            fix: Some(run_on(ARRANGE, "plate.arrange", plate)),
        }));
    }
    let Solids {
        solids,
        owners,
        supports,
        ranks: _,
    } = solids;
    Ok(Arc::new(Prepared {
        key: key.clone(),
        solids,
        meshes: Arc::clone(meshes),
        plan: Mutex::default(),
        owners,
        supports,
        exposures: print.exposures.clone(),
        stands_on: found.stands_on.clone(),
        screen: print.screen,
        edges: narrowed(print).settings.edges,
        file: print.file.clone(),
        cuts,
        layer_mm: print.layer_mm,
        layers,
    }))
}

/// The times the parts on a plate get.
#[derive(Debug, Default)]
pub(super) struct Times {
    /// For each body, its time by its place among the times, shortest first.
    ranks: Vec<u8>,
    /// As [`SliceInfo::exposures`](super::SliceInfo::exposures) gives them.
    pub(super) exposures: Vec<ExposureOf>,
    /// The models that cannot have their own time and get the resin's.
    pub(super) lost: Vec<ObjectId>,
    /// As [`SliceInfo::same_times`](super::SliceInfo::same_times) gives them.
    pub(super) same: Vec<ObjectId>,
    /// As [`SliceInfo::supports_same`](super::SliceInfo::supports_same) tells.
    pub(super) supports_same: bool,
}

/// The time each of `parts` is to be lit, seconds, with its place in `parts`: the supports first,
/// then the models, each in the order given, which is the order in which a file with few times
/// keeps them. A part is a body's role and its model's own exposure, if it has one. A model gets
/// that time, else `resin_s`; a support gets `support_s`, else the time of its model.
pub(crate) fn part_times(
    parts: &[(BodyRole, Option<f64>)],
    resin_s: f64,
    support_s: Option<f64>,
) -> Vec<(usize, f64)> {
    let mut times: Vec<(usize, f64)> = parts
        .iter()
        .map(|&(role, own_s)| {
            let model_s = own_s.unwrap_or(resin_s);
            match role {
                BodyRole::Support => support_s.unwrap_or(model_s),
                BodyRole::Part | BodyRole::Cavity | BodyRole::Infill => model_s,
            }
        })
        .enumerate()
        .collect();
    times.sort_by_key(|&(at, _)| parts[at].0 != BodyRole::Support);
    times
}

/// Gives each of `bodies` its time, as [`part_times`] says. `print`, which holds the resin's time,
/// is given the shortest time and what each later picture adds, or, where less time is drawn darker,
/// the longest time and the grey of each time, `half_grey` being the grey that cures half as much.
/// Those times are the ones the greys the file holds give.
fn give_times(
    document: &Document,
    bodies: &[Body],
    print: &mut PrintSettings,
    half_grey: u8,
) -> Times {
    if bodies.is_empty() {
        return Times::default();
    }
    let parts: Vec<(BodyRole, Option<f64>)> = bodies
        .iter()
        .map(|body| {
            let own_s = document.object(body.model).and_then(own_time_s);
            (body.role, own_s)
        })
        .collect();
    let times = part_times(&parts, print.exposure_s, print.support_exposure_s);
    let parts_s: Vec<f64> = times.iter().map(|&(_, part_s)| part_s).collect();
    let mut plan = plan_times(print.exposures.way, print.exposure_s, &parts_s);
    let shades = plan.hold_greys(half_grey, &print.file);
    // Ranks and lost places go by the order of `times`, and are turned back to that of `bodies`.
    let mut ranks = vec![0; bodies.len()];
    for (&(at, _), &rank) in times.iter().zip(&plan.ranks) {
        ranks[at] = rank;
    }
    let lost: BTreeSet<usize> = plan.lost.iter().map(|&place| times[place].0).collect();
    // The bodies whose own time the file draws as it draws another.
    let mut same = BTreeSet::new();
    let mut supports_same = false;
    for (place, &(at, _)) in times.iter().enumerate() {
        if !plan.joined(&parts_s, place) {
            continue;
        }
        let (role, own_s) = parts[at];
        if role == BodyRole::Support {
            supports_same |= print.support_exposure_s.is_some();
        } else if own_s.is_some() {
            same.insert(at);
        }
    }
    print.exposure_s = plan.base_s();
    print.exposures.added_s = plan.added_s();
    let greys = print.exposures.way == TimesWay::Grey;
    print.exposures.shades = shades;

    // Each model once, in the order of the bodies.
    let models = |wanted: &dyn Fn(usize) -> bool| {
        let mut models: Vec<ObjectId> = Vec::new();
        for (at, body) in bodies.iter().enumerate() {
            if body.role != BodyRole::Support && wanted(at) && !models.contains(&body.model) {
                models.push(body.model);
            }
        }
        models
    };
    let exposure = |seconds: f64, lights: &dyn Fn(u8) -> bool| ExposureOf {
        seconds,
        supports: bodies
            .iter()
            .zip(&ranks)
            .any(|(body, &rank)| body.role == BodyRole::Support && lights(rank)),
        models: models(&|at| lights(ranks[at])),
    };
    let exposures = if greys {
        let shorter = (0u8..).zip(&plan.times_s);
        let shorter = shorter.take(plan.times_s.len().saturating_sub(1));
        std::iter::once(exposure(print.exposure_s, &|_| true))
            .chain(shorter.map(|(of, &seconds)| exposure(seconds, &|rank| rank == of)))
            .collect()
    } else {
        let added_s = print.exposures.added_s.iter().copied();
        (0u8..)
            .zip(std::iter::once(print.exposure_s).chain(added_s))
            .map(|(picture, seconds)| exposure(seconds, &|rank| rank >= picture))
            .collect()
    };
    let lost = models(&|at| lost.contains(&at));
    let same = models(&|at| same.contains(&at));
    Times {
        ranks,
        exposures,
        lost,
        same,
        supports_same,
    }
}

/// The solids of a plate, and what each of their places is.
struct Solids {
    solids: Vec<Solid>,
    /// For each solid, the model of each of its places.
    owners: Vec<Vec<ObjectId>>,
    /// For each solid, whether each of its places is a support.
    supports: Vec<Vec<bool>>,
    /// For each solid, the rank of the time of each of its places.
    ranks: Vec<Vec<u8>>,
}

/// The bodies as solids to cut: those with one mesh whose placements differ only by a turn about
/// the vertical and a shift are one solid with several places. `ranks` are those of the bodies;
/// empty where they have none.
fn solids(bodies: &[Body], ranks: &[u8]) -> Solids {
    let mut made = Solids {
        solids: Vec::new(),
        owners: Vec::new(),
        supports: Vec::new(),
        ranks: Vec::new(),
    };
    for (at, body) in bodies.iter().enumerate() {
        let support = body.role == BodyRole::Support;
        let rank = ranks.get(at).copied().unwrap_or(0);
        let known = made.solids.iter().enumerate().find_map(|(at, solid)| {
            (solid.hash == body.hash && solid.skin == body.skin)
                .then(|| spot(body.placement * solid.shape.inverse()))
                .flatten()
                .map(|spot| (at, spot))
        });
        match known {
            Some((at, spot)) => {
                made.solids[at].places.push(spot);
                made.owners[at].push(body.model);
                made.supports[at].push(support);
                made.ranks[at].push(rank);
            }
            None => {
                made.solids.push(Solid {
                    mesh: body.mesh.clone(),
                    hash: body.hash,
                    shape: body.placement,
                    skin: body.skin.clone(),
                    places: vec![PlateSpot {
                        turn: 0.0,
                        shift: glam::DVec2::ZERO,
                    }],
                });
                made.owners.push(vec![body.model]);
                made.supports.push(vec![support]);
                made.ranks.push(vec![rank]);
            }
        }
    }
    made
}

/// `apart` as a turn about the vertical and a shift over the plate, when it is nothing else.
fn spot(apart: DAffine3) -> Option<PlateSpot> {
    let turn = apart.matrix3.x_axis.y.atan2(apart.matrix3.x_axis.x);
    let flat = apart
        .matrix3
        .abs_diff_eq(DMat3::from_rotation_z(turn), SAME)
        && apart.translation.z.abs() <= SAME;
    flat.then(|| PlateSpot {
        turn,
        shift: apart.translation.truncate(),
    })
}

/// The button that leads to the setting `setting`.
fn fill_in(setting: &str) -> crate::Fix {
    let setting = ParamName::new(setting).expect("a resin setting name is valid");
    button(FILL_IN, FixAct::FillIn { setting })
}

/// The needed values of the resin in use that are not filled in.
fn incomplete(document: &Document, plate: ObjectId) -> Option<Refusal> {
    let mut resin = plate::picked_resin(document, plate)?;
    let step = plate::slice_step(document, plate)?;
    for (setting, value) in &mut resin.values {
        if let Some(used) = step.value(setting) {
            value.clone_from(used);
        }
    }
    let machine = plate::machine(document, plate);
    let missing = plate::missing(machine.as_ref(), &resin);
    let first = missing.first()?;
    let labels: Vec<String> = missing
        .iter()
        .map(|field| field.def.label.to_lowercase())
        .collect();
    let why: Message = message(MISSING)
        .with_arg(name("resin"), Value::Text(resin.name.clone()))
        .with_arg(name("settings"), Value::Text(labels.join(", ")));
    Some(Refusal {
        why,
        fix: Some(fill_in(first.def.name.as_str())),
    })
}

/// The first thing by which the plate differs from `key`, or none when it does not.
///
/// A model that came and has no box yet may turn out to stand beside the plate, so it is no
/// difference before its box is known. `names` names the models of `key`.
pub(super) fn difference(
    key: &SliceKey,
    now: &Input,
    names: &BTreeMap<ObjectId, String>,
) -> Option<Message> {
    let called = |id| names.get(&id).map_or("", String::as_str);
    match (key.cut, now.key.cut) {
        (Some(old), Some(new)) => {
            if old.screen != new.screen
                || old.height_mm != new.height_mm
                || key.file != now.key.file
            {
                return Some(message(MACHINE));
            }
            if old.layer_mm != new.layer_mm {
                return Some(message(LAYER_HEIGHT));
            }
            if old != new {
                return Some(message(ANTI_ALIASING));
            }
        }
        (None, None) => {}
        _ => return Some(message(RESIN)),
    }
    if key.repairs != now.key.repairs {
        return Some(message(REPAIRS));
    }
    for old in &key.models {
        let id = old.model;
        let Some(new) = now.key.models.iter().find(|new| new.model == id) else {
            let why = if now.beside.contains(&id) {
                MOVED
            } else if now.hidden.contains(&id) {
                HIDDEN
            } else if now.tools.contains(&id) {
                TOOL
            } else {
                REMOVED
            };
            return Some(named(why, called(id)));
        };
        if old.shape != new.shape {
            return Some(named(CHANGED, called(id)));
        }
        if old.frame != new.frame {
            return Some(named(MOVED, called(id)));
        }
    }
    let new = now.key.models.iter().find(|new| {
        !now.unplaced.contains(&new.model) && !key.models.iter().any(|old| old.model == new.model)
    });
    if let Some(new) = new {
        return Some(named(ADDED, called(new.model)));
    }
    (key.ranks != now.key.ranks
        || key.shades != now.key.shades
        || key.split_from != now.key.split_from)
        .then(|| message(TIMES))
}

/// The name of a model that is not in `key` and whose shape is still being worked out: it may turn
/// out to stand on the plate. `names` names the models.
pub(super) fn awaited<'a>(
    key: &SliceKey,
    now: &Input,
    names: &'a BTreeMap<ObjectId, String>,
) -> Option<&'a str> {
    let new = now
        .waiting
        .iter()
        .find(|&&id| !key.models.iter().any(|old| old.model == id))?;
    Some(names.get(new).map_or("", String::as_str))
}
