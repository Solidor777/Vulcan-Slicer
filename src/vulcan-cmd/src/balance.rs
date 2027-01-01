// SPDX-License-Identifier: AGPL-3.0-only
//! Where the weight of the models on a plate falls, and the area with which they touch it. Each
//! model is weighed by itself in the background, and judged with those attached to it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{DAffine3, DMat3, DVec2, DVec3};
use vulcan_geom::mass::mass;
use vulcan_geom::{Box3, Mesh, placed_bounds};
use vulcan_graph::eval::{ShapeKey, StepState, visible};
use vulcan_graph::frames::attachment;
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::{BodyPart, Document, KindId, ObjectId, Value, built_in_name as name};
use vulcan_io::MeshStore;
use vulcan_profile::MachineValues;
use vulcan_task::{Queue, Task, TaskContext, TaskEnd};

use crate::checks::Sources;
use crate::engine::Engine;
use crate::plate;
use crate::slice::{beside_plate, failed_step, mesh_of};

#[cfg(test)]
mod tests;

/// The layer that counts as touching the plate when the plate has no layer height, millimetres.
const LAYER_MM: f64 = 0.05;

/// How far outside the area that touches the plate the middle of the weight may fall and the print
/// still count as stable, millimetres.
const REACH_MM: f64 = 1.0;

/// The weight of one model of a plate over the area that holds it: of the models that stand on the
/// plate by themselves, each with what is attached to it and its supports, the one that is nearest
/// to tipping or furthest past it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Balance {
    /// The model that stands on the plate, to which the others of its stack are attached.
    pub model: ObjectId,
    /// Whether more than one model of the plate was judged.
    pub several: bool,
    /// The middle of the weight, millimetres on the plate.
    pub middle: DVec3,
    /// The corners, lowest and highest, of the box round the places lower than one layer,
    /// millimetres on the plate.
    pub contact: [DVec2; 2],
    /// Whether the middle falls in that box or within 1 mm of it.
    pub stable: bool,
}

/// What one model adds to the balance, with the model not moved along the plate.
#[derive(Debug, Clone, Copy)]
struct Share {
    volume_mm3: f64,
    /// The volume times the middle of its weight.
    moment: DVec3,
    /// None where nothing of the model is lower than one layer.
    contact: Option<[DVec2; 2]>,
    bounds: Box3,
}

/// What a share is worked out from. A move along the plate changes none of it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct MadeFrom {
    shape: ShapeKey,
    /// How the model is turned and scaled.
    turned: DMat3,
    height_mm: f64,
    layer_mm: f64,
}

/// One visible model that is not a tool.
struct Held {
    plate: ObjectId,
    /// The model it stands on the plate with: itself, unless it is attached.
    on: ObjectId,
    /// Where it stands along the plate, millimetres.
    shift: DVec2,
    /// Where the share stands along the plate. A turn about a point moves the origin of the model,
    /// so an outdated share stays where it was.
    share_shift: DVec2,
    /// The refresh in which `wanted` last changed: the later, the sooner it is weighed.
    since: u64,
    wanted: MadeFrom,
    /// What the last weighing that ended was made from.
    made_from: Option<MadeFrom>,
    share: Option<Share>,
}

/// The one weighing under way.
struct Running {
    model: ObjectId,
    made_from: MadeFrom,
    /// Gives nothing when a mesh cannot be read or the work is stopped.
    task: Task<Option<Share>>,
}

/// The balance of each plate of the open project, one model weighed after another.
#[derive(Default)]
pub(crate) struct Balances {
    models: BTreeMap<ObjectId, Held>,
    running: Option<Running>,
    plates: BTreeMap<ObjectId, Arc<Balance>>,
    /// How many times the document or the results of the steps have been taken in.
    refreshes: u64,
}

impl Balances {
    /// Forgets every model and stops the weighing under way.
    pub(crate) fn clear(&mut self) {
        *self = Balances::default();
    }

    /// Takes in a changed document or new results of steps.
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
            if tools.contains(&id)
                || !visible(document, id)
                || failed_step(document, evaluator, id).is_some()
            {
                continue;
            }
            let Some(&Value::Ref(Some(plate_of))) = model.value(&name("plate")) else {
                continue;
            };
            let Some(shape) = evaluator.shape_key(id) else {
                continue;
            };
            let frame = evaluator.frames().end(id);
            let layer_mm = plate::layer_mm(document, id);
            let wanted = MadeFrom {
                shape,
                turned: frame.matrix3,
                height_mm: frame.translation.z,
                layer_mm: if layer_mm > 0.0 { layer_mm } else { LAYER_MM },
            };
            let shift = frame.translation.truncate();
            let on = stands_on(document, id);
            let mut held = before.remove(&id).unwrap_or(Held {
                plate: plate_of,
                on,
                shift,
                share_shift: shift,
                since: self.refreshes,
                wanted,
                made_from: None,
                share: None,
            });
            if held.wanted != wanted {
                held.since = self.refreshes;
            }
            held.plate = plate_of;
            held.on = on;
            held.shift = shift;
            held.wanted = wanted;
            if held.made_from == Some(wanted) {
                held.share_shift = shift;
            }
            self.models.insert(id, held);
        }
        if let Some(running) = &self.running
            && self.models.get(&running.model).map(|held| held.wanted) != Some(running.made_from)
        {
            // Dropping the task stops it.
            self.running = None;
        }
        self.start(sources);
        self.combine(sources);
    }

    /// Takes in an ended weighing and starts the next. True when a balance has changed.
    pub(crate) fn poll(&mut self, sources: &Sources<'_>) -> bool {
        let Some(mut running) = self.running.take() else {
            return false;
        };
        let Some(end) = running.task.try_take() else {
            self.running = Some(running);
            return false;
        };
        if let Some(held) = self.models.get_mut(&running.model) {
            // A weighing that failed is not tried again from the same things.
            held.made_from = Some(running.made_from);
            held.share_shift = held.shift;
            held.share = match end {
                TaskEnd::Done(share) => share,
                TaskEnd::Cancelled | TaskEnd::Panicked(_) => None,
            };
        }
        self.start(sources);
        self.combine(sources)
    }

    /// Starts weighing the model changed last among those that are due, when none is under way.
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
        let mut due: Vec<(ObjectId, &Held)> = self
            .models
            .iter()
            .filter(|(_, held)| held.made_from != Some(held.wanted))
            .map(|(&model, held)| (model, held))
            .collect();
        due.sort_by_key(|(_, held)| Reverse(held.since));
        for (model, held) in due {
            let ready = scene::steps_of(document, model).iter().all(|&step| {
                matches!(
                    evaluator.state(model, step).state,
                    StepState::Ready | StepState::Off
                )
            });
            let Some(Ok(mut parts)) = ready.then(|| evaluator.parts(model, None)) else {
                continue;
            };
            for part in &mut parts {
                part.placement.translation -= held.shift.extend(0.0);
            }
            let made_from = held.wanted;
            let meshes = Arc::clone(meshes);
            let task = pool.submit(Queue::LivePreview, "engine.balance", move |task| {
                weigh(&parts, &meshes, made_from.layer_mm, task)
            });
            self.running = Some(Running {
                model,
                made_from,
                task,
            });
            return;
        }
    }

    /// Judges the models of each plate. True when a balance has changed.
    fn combine(&mut self, sources: &Sources<'_>) -> bool {
        let mut shares: BTreeMap<ObjectId, BTreeMap<ObjectId, Vec<(DVec2, Share)>>> =
            BTreeMap::new();
        for held in self.models.values() {
            if let Some(share) = held.share {
                shares
                    .entry(held.plate)
                    .or_default()
                    .entry(held.on)
                    .or_default()
                    .push((held.share_shift, share));
            }
        }
        let plates = shares
            .into_iter()
            .filter_map(|(on, models)| {
                let screen_mm = plate::machine(sources.document, on)
                    .map(|machine| MachineValues::of(&machine).size_mm);
                let judged: Vec<Balance> = models
                    .into_iter()
                    .filter_map(|(model, shares)| together(model, &shares, screen_mm))
                    .collect();
                let several = judged.len() > 1;
                let worst = judged
                    .into_iter()
                    .max_by(|a, b| past_edge_mm(a).total_cmp(&past_edge_mm(b)))?;
                Some((on, Arc::new(Balance { several, ..worst })))
            })
            .collect();
        let changed = self.plates != plates;
        self.plates = plates;
        changed
    }
}

/// The model that `model` stands on the plate with: the one at the end of the chain of
/// attachments that starts at it.
pub(crate) fn stands_on(document: &Document, model: ObjectId) -> ObjectId {
    let mut at = model;
    // The document refuses a chain that comes back to a model.
    while let Some(object) = document.object(at)
        && attachment(document, object).is_some()
        && let Some(&Value::Ref(Some(parent))) = object.value(&name("parent"))
    {
        at = parent;
    }
    at
}

/// How far the middle of the weight of `balance` falls outside the box round what touches the
/// plate, millimetres; below 0, how far inside its nearest side.
fn past_edge_mm(balance: &Balance) -> f64 {
    let over = balance.middle.truncate();
    let [min, max] = balance.contact;
    let outside = over.distance(over.clamp(min, max));
    if outside > 0.0 {
        outside
    } else {
        -(over - min).min(max - over).min_element()
    }
}

/// The balance of `model`, whose stack has `shares`, each moved along the plate by its shift. A
/// part beside the plate of a build volume of `volume_mm` does not print and has no part in it.
/// None without volume or without a place lower than one layer.
fn together(
    model: ObjectId,
    shares: &[(DVec2, Share)],
    volume_mm: Option<DVec3>,
) -> Option<Balance> {
    let mut volume_mm3 = 0.0;
    let mut moment = DVec3::ZERO;
    let mut contact: Option<[DVec2; 2]> = None;
    for &(shift, share) in shares {
        let bounds = Box3 {
            min: share.bounds.min + shift.extend(0.0),
            max: share.bounds.max + shift.extend(0.0),
        };
        if volume_mm.is_some_and(|volume| beside_plate(bounds, volume)) {
            continue;
        }
        volume_mm3 += share.volume_mm3;
        moment += share.moment + share.volume_mm3 * shift.extend(0.0);
        if let Some([min, max]) = share.contact {
            let [min, max] = [min + shift, max + shift];
            contact = Some(contact.map_or([min, max], |[low, high]| [low.min(min), high.max(max)]));
        }
    }
    let [min, max] = contact?;
    if volume_mm3 <= 0.0 {
        return None;
    }
    let middle = moment / volume_mm3;
    let over = middle.truncate();
    Some(Balance {
        model,
        several: false,
        middle,
        contact: [min, max],
        stable: over.distance(over.clamp(min, max)) <= REACH_MM,
    })
}

/// The share of a model made of `parts`, whose places lower than `layer_mm` touch the plate. None
/// for a model without corners, when a mesh cannot be read or the work is stopped.
fn weigh(
    parts: &[BodyPart],
    meshes: &MeshStore,
    layer_mm: f64,
    task: &TaskContext,
) -> Option<Share> {
    vulcan_prof::scope!(crate::CMD, "balance.weigh");
    let mut volume_mm3 = 0.0;
    let mut moment = DVec3::ZERO;
    let mut low: Option<Box3> = None;
    let mut bounds: Option<Box3> = None;
    for part in parts {
        task.check().ok()?;
        let mesh = mesh_of(&part.mesh, meshes).ok()?;
        let weight = mass(&mesh, &part.placement);
        volume_mm3 += weight.volume_mm3;
        moment += weight.volume_mm3 * weight.middle;
        if let Some(around) = placed_bounds(&mesh, &part.placement) {
            bounds = Some(bounds.map_or(around, |held| held.union(around)));
        }
        if let Some(under) = box_below(&mesh, &part.placement, layer_mm) {
            low = Some(low.map_or(under, |held| held.union(under)));
        }
    }
    let contact = low.map(|around| [around.min, around.max].map(DVec3::truncate));
    Some(Share {
        volume_mm3,
        moment,
        contact,
        bounds: bounds?,
    })
}

/// The box round the surface of `mesh` under the height `top_mm`: that of its corners below and
/// of the places where its edges cross that height. None where the whole mesh is higher.
fn box_below(mesh: &Mesh, placement: &DAffine3, top_mm: f64) -> Option<Box3> {
    let places = (0..mesh.faces.len()).flat_map(|face| {
        let corners = mesh
            .corners(face)
            .map(|corner| placement.transform_point3(corner.as_dvec3()));
        [0, 1, 2].into_iter().flat_map(move |at| {
            let (from, to) = (corners[at], corners[(at + 1) % 3]);
            let below = from.z < top_mm;
            let crossing = (below != (to.z < top_mm))
                .then(|| from.lerp(to, (top_mm - from.z) / (to.z - from.z)));
            below.then_some(from).into_iter().chain(crossing)
        })
    });
    Box3::of(places)
}

impl Engine {
    /// The balance of the models on `plate` as far as they have been weighed: this reads what is
    /// known and works nothing out. None where no weighed model prints, or none reaches the plate.
    pub fn balance(&self, plate: ObjectId) -> Option<Arc<Balance>> {
        self.balances.plates.get(&plate).cloned()
    }
}
