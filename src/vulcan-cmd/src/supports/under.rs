// SPDX-License-Identifier: AGPL-3.0-only
//! Adding a support under each of several places, of one model or of several, as one change.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{FRAC_PI_4, TAU};
use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Spot;
use vulcan_geom::surface::SurfaceCache;
use vulcan_graph::built_in_name as name;
use vulcan_graph::copies;
use vulcan_graph::scene::{self, EDIT_SUPPORTS, MODEL, SUPPORTS};
use vulcan_graph::{
    Bodies, Document, KindId, Message, ObjectId, ParamType, ParamValues, QualifiedName, Supports,
    Value,
};
use vulcan_ops::edit_supports::{described, try_edit};
use vulcan_ops::supports::{empty_set, model_parts, starting_base};
use vulcan_support::placed::ModelParts;
use vulcan_support::{Base, SupportType};
use vulcan_task::{Queue, TaskContext};

use super::hand::{
    edit_setting, held_by_hand, needed_model, push_edits, same_tip, spot_value, surface_spot,
    tried_types, type_for,
};
use super::rules::{is_kind, items};
use crate::command::{command_id, schema, setting};
use crate::issues::SAME_MM;
use crate::objects::reference;
use crate::profiles::{SharedLibrary, refusal};
use crate::{
    CommandContext, CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, MessageDef,
    Registrar, RegistryError,
};

#[cfg(test)]
mod tests;

const LOST: &str = "support.not_held";
const NOTHING_DOWN: &str = "support.nothing_down";

/// How far from a named place the underside of the model may be, mm.
const REACH_MM: f32 = 1.0;

/// The type where the model has no support rule or hand edit.
const FIRST_TYPE: &str = "Medium";

/// The directions that faces of an underside face: straight down, eight tilted by 45 degrees and
/// sixteen by 65. A search by facing takes faces within 30 degrees, so these cover the faces that
/// look down at all, those of a sharp point among them.
fn downwards() -> impl Iterator<Item = Vec3> {
    let ring = |ways: u8, tilt: f32| {
        (0..ways).map(move |way| {
            let (sin, cos) = (f32::from(way) * TAU / f32::from(ways)).sin_cos();
            let (out, down) = tilt.sin_cos();
            Vec3::new(cos * out, sin * out, -down)
        })
    };
    let steep = ring(16, 65.0_f32.to_radians());
    std::iter::once(Vec3::NEG_Z)
        .chain(ring(8, FRAC_PI_4))
        .chain(steep)
}

/// The place of the underside of `model` nearest to `there`, which is in the coordinates of its
/// description.
fn underside(model: &ModelParts, there: DVec3) -> Option<Spot> {
    let far = |spot: &Spot| model.frame.transform_point3(spot.at).distance(there);
    downwards()
        .filter_map(|facing| surface_spot(model, (there, facing), REACH_MM, None))
        .min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// The type of the last support rule or hand edit of `model`.
fn last_type(document: &Document, model: ObjectId) -> Option<String> {
    let steps = scene::steps_of(document, model);
    steps.into_iter().rev().find_map(|step| {
        let list = if is_kind(document, step, SUPPORTS) {
            "rules"
        } else if is_kind(document, step, EDIT_SUPPORTS) {
            "edits"
        } else {
            return None;
        };
        let mut items = items(document, step, list).iter().rev();
        items.find_map(|item| match item.values.get(&name("type")) {
            Some(Value::Text(wanted)) if !wanted.is_empty() => Some(wanted.clone()),
            _ => None,
        })
    })
}

fn message(key: &str) -> Message {
    Message::parse(key).expect("a built-in message key is valid")
}

/// The message that `lost` of `of` places get no support.
fn not_held(lost: usize, of: usize) -> Message {
    message(LOST)
        .with_arg(name("lost"), Value::Int(lost as i64))
        .with_arg(name("of"), Value::Int(of as i64))
}

/// One model whose underside is to be held at some places.
struct Under {
    model: ObjectId,
    bodies: Arc<Bodies>,
    /// On the plate.
    places: Vec<DVec3>,
    wanted: String,
    copied: Vec<ParamValues>,
    types: Vec<SupportType>,
    /// Whether the model has no supports and stands on the plate, where it stays.
    on_plate: bool,
}

/// The supports that stand under one model.
struct Found {
    model: ObjectId,
    adds: Vec<(Spot, ParamValues)>,
    copied: Vec<ParamValues>,
    on_plate: bool,
}

/// What the search of `model` for places to hold it at `places` needs, with supports of the
/// type `params` names.
fn under(
    start: &JobStart<'_>,
    params: &ParamValues,
    model: ObjectId,
    places: Vec<DVec3>,
    library: &SharedLibrary,
) -> Result<Under, CommandError> {
    let document = start.session.editor().document();
    let bodies = start
        .shapes
        .bodies(model, None)
        .map_err(CommandError::Failed)?;
    let wanted = match params.get(&name("type")) {
        Some(Value::Text(wanted)) if !wanted.is_empty() => wanted.clone(),
        _ => last_type(document, model).unwrap_or_else(|| FIRST_TYPE.to_owned()),
    };
    let copied = vec![type_for(document, model, &wanted, library)?];
    let types = tried_types(document, model, &copied);
    // A model without supports that stands on the plate stays there.
    let on_plate = bodies.supports.is_none()
        && start
            .shapes
            .world_box(model)
            .is_some_and(|bounds| bounds.min.z <= SAME_MM);
    Ok(Under {
        model,
        bodies,
        places,
        wanted,
        copied,
        types,
        on_plate,
    })
}

/// The list of places the run gives.
fn given_places(params: &ParamValues) -> Vec<DVec3> {
    match params.get(&name("at")) {
        Some(Value::List(places)) => places
            .iter()
            .filter_map(|place| match place {
                &Value::Point3(at) => Some(at),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Tries a support under each place of `under`: those that stand, and why the first of the
/// others does not.
fn search(
    under: Under,
    edits_ty: &ParamType,
    surfaces: &SurfaceCache,
    task: &TaskContext,
    mut progress: impl FnMut(usize),
) -> Result<(Found, Option<Message>), CommandError> {
    // A cancelled job's error is dropped with it.
    let stopped = |_| refusal("Stopped.".to_owned());
    let bodies = if under.on_plate {
        let base = Base {
            lift_mm: 0.0,
            ..starting_base()
        };
        Arc::new(Bodies {
            supports: Some(Supports {
                set: Arc::new(empty_set(base)),
                placement: DAffine3::IDENTITY,
            }),
            ..(*under.bodies).clone()
        })
    } else {
        under.bodies
    };
    // The places are searched in the coordinates of the description, which a model without
    // supports gets raised by the lift that its first support gives it.
    let (there, lift, to_there) = match &bodies.supports {
        Some(supports) => (
            described(&bodies, &supports.placement),
            supports.set.base.lift_mm,
            supports.placement.inverse(),
        ),
        None => {
            let lift = starting_base().lift_mm;
            let raise = DAffine3::from_translation(DVec3::Z * f64::from(lift));
            ((*bodies).clone(), lift, raise)
        }
    };
    let parts = model_parts(&there, lift, surfaces, task).map_err(stopped)?;
    let mut adds = Vec::new();
    let mut why = None;
    for &at in &under.places {
        progress(1);
        let Some(spot) = underside(&parts, to_there.transform_point3(at)) else {
            continue;
        };
        let values = ParamValues::from([
            (name("spot"), spot_value(spot)),
            (name("type"), Value::Text(under.wanted.clone())),
        ]);
        let item = edits_ty
            .new_item(&name("add"), &values, &[])
            .map_err(CommandError::Params)?;
        // Tips do not stand in each other's way, so each is tried by itself.
        let tried = try_edit(&bodies, &item, &under.types, surfaces, task).map_err(stopped)?;
        match tried {
            Ok(_) => adds.push((spot, item.values)),
            Err(reason) => why = why.or(Some(reason)),
        }
    }
    let found = Found {
        model: under.model,
        adds,
        copied: under.copied,
        on_plate: under.on_plate,
    };
    Ok((found, why))
}

/// Records the supports of `found` that the model does not have yet. Linked copies share the
/// steps that hold them, and another run may have recorded them since this one started.
fn record(context: &mut CommandContext<'_>, found: Found) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let held = held_by_hand(document, context.shapes(), found.model);
    let adds: Vec<_> = found
        .adds
        .into_iter()
        .filter(|(spot, _)| !held.iter().any(|&at| same_tip(at, spot.at)))
        .map(|(_, values)| ("add", values))
        .collect();
    if adds.is_empty() {
        return Ok(());
    }
    // The step that the edits follow would else raise a model that stands.
    push_edits(context, found.model, adds, found.copied, found.on_plate)
}

/// The job that searches each of `unders` and records what stands, all as one change.
fn job(
    unders: Vec<Under>,
    edits_ty: ParamType,
    surfaces: &Arc<SurfaceCache>,
) -> Result<JobWork, CommandError> {
    let surfaces = Arc::clone(surfaces);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            vulcan_prof::scope!(crate::CMD, "support.place_under");
            let of: usize = unders.iter().map(|under| under.places.len()).sum();
            let mut done = 0;
            let mut found = Vec::new();
            // Why the first place that was tried takes no support.
            let mut why = None;
            for under in unders {
                let (one, reason) = search(under, &edits_ty, &surfaces, task, |places| {
                    task.set_progress(done as f32 / of as f32);
                    done += places;
                })?;
                found.push(one);
                why = why.or(reason);
            }
            let stand: usize = found.iter().map(|one| one.adds.len()).sum();
            if stand == 0 {
                let why = why.unwrap_or_else(|| message(NOTHING_DOWN));
                return Err(CommandError::Failed(why));
            }
            let finish: JobFinish = Box::new(move |context| {
                if stand < of {
                    context.say(not_held(of - stand, of));
                }
                found.into_iter().try_for_each(|one| record(context, one))
            });
            Ok(finish)
        }),
    })
}

/// The job of `support.place_under`.
fn start_one(
    start: &JobStart<'_>,
    params: &ParamValues,
    library: &SharedLibrary,
    surfaces: &Arc<SurfaceCache>,
) -> Result<JobWork, CommandError> {
    let model = needed_model(start.session, params)?;
    let one = under(start, params, model, given_places(params), library)?;
    job(vec![one], edit_setting(start.session, "edits"), surfaces)
}

/// The job of `support.place_all`. Linked copies are one shape with one set of supports, so the
/// places of the first of them that is named stand for all.
fn start_all(
    start: &JobStart<'_>,
    params: &ParamValues,
    library: &SharedLibrary,
    surfaces: &Arc<SurfaceCache>,
) -> Result<JobWork, CommandError> {
    let document = start.session.editor().document();
    let models = match params.get(&name("models")) {
        Some(Value::RefList(models)) => models.as_slice(),
        _ => &[],
    };
    let mut places: BTreeMap<ObjectId, Vec<DVec3>> = BTreeMap::new();
    for (&model, at) in models.iter().zip(given_places(params)) {
        places.entry(model).or_default().push(at);
    }
    let mut taken = BTreeSet::new();
    let unders = places
        .into_iter()
        .filter(|&(model, _)| taken.insert(copies::set_of(document, model)[0]))
        .map(|(model, at)| under(start, params, model, at, library))
        .collect::<Result<Vec<_>, _>>()?;
    job(unders, edit_setting(start.session, "edits"), surfaces)
}

/// Registers the commands `support.place_under` and `support.place_all`.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    library: &SharedLibrary,
) -> Result<(), RegistryError> {
    for (key, english) in [
        (LOST, "{lost} of {of} places got no support."),
        (NOTHING_DOWN, "Nothing near this place faces down."),
    ] {
        let key = QualifiedName::parse(key).expect("a built-in message key is valid");
        registrar.message(MessageDef::new(key, english))?;
    }
    let places = ParamType::List {
        item: Box::new(ParamType::Point3),
        min_len: 1,
        max_len: usize::MAX,
    };
    let wanted = ParamType::Text {
        multiline: false,
        max_chars: 255,
    };
    let at = setting(
        "at",
        "Places",
        places,
        None,
        "Where the model is to be held, on the plate.",
    );
    let support_type = setting(
        "type",
        "Support type",
        wanted,
        Some(Value::Text(String::new())),
        "Empty for the model's last one.",
    );
    let settings = vec![
        reference("model", "Model", "The model; empty for the selected one."),
        at.clone(),
        support_type.clone(),
    ];
    let models = ParamType::RefList {
        kinds: vec![KindId::parse(MODEL).expect("a built-in kind id is valid")],
    };
    let all = vec![
        setting("models", "Models", models, None, "The model of each place."),
        at,
        support_type,
    ];
    let library = SharedLibrary::clone(library);
    let surfaces: Arc<SurfaceCache> = Arc::default();
    let (held, cache) = (SharedLibrary::clone(&library), Arc::clone(&surfaces));
    let command = CommandDef::job(
        command_id("support.place_under"),
        "Support",
        move |job, params| start_one(job, params, &held, &cache),
    );
    registrar.command(command.with_params(schema(settings)).internal())?;
    let command = CommandDef::job(
        command_id("support.place_all"),
        "Support all",
        move |job, params| start_all(job, params, &library, &surfaces),
    );
    registrar.command(command.with_params(schema(all)).internal())
}
