// SPDX-License-Identifier: AGPL-3.0-only
//! Adding a support under each of several places, as one change.

use std::f32::consts::{FRAC_PI_4, TAU};
use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Spot;
use vulcan_geom::surface::SurfaceCache;
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, EDIT_SUPPORTS, SUPPORTS};
use vulcan_graph::{
    Bodies, Document, Message, ObjectId, ParamType, ParamValues, QualifiedName, Supports, Value,
};
use vulcan_ops::edit_supports::{described, try_edit};
use vulcan_ops::supports::{empty_set, model_parts, starting_base};
use vulcan_support::placed::ModelParts;
use vulcan_support::{Base, Raft};
use vulcan_task::Queue;

use super::hand::{
    edit_setting, needed_model, push_edits, spot_value, surface_spot, tried_types, type_for,
};
use super::rules::{is_kind, items};
use crate::command::{command_id, schema, setting};
use crate::issues::SAME_MM;
use crate::objects::reference;
use crate::profiles::{SharedLibrary, refusal};
use crate::{
    CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, MessageDef, Registrar,
    RegistryError,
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

/// The job that tries a support under each place and records those that stand.
fn start(
    start: &JobStart<'_>,
    params: &ParamValues,
    library: &SharedLibrary,
    surfaces: &Arc<SurfaceCache>,
) -> Result<JobWork, CommandError> {
    let session = start.session;
    let document = session.editor().document();
    let model = needed_model(session, params)?;
    let bodies = start
        .shapes
        .bodies(model, None)
        .map_err(CommandError::Failed)?;
    let places: Vec<DVec3> = match params.get(&name("at")) {
        Some(Value::List(places)) => places
            .iter()
            .filter_map(|place| match place {
                &Value::Point3(at) => Some(at),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let wanted = match params.get(&name("type")) {
        Some(Value::Text(wanted)) if !wanted.is_empty() => wanted.clone(),
        _ => last_type(document, model).unwrap_or_else(|| FIRST_TYPE.to_owned()),
    };
    let copied = vec![type_for(document, model, &wanted, library)?];
    let types = tried_types(document, model, &copied);
    let edits_ty = edit_setting(session, "edits");
    let surfaces = Arc::clone(surfaces);
    // A model without supports that stands on the plate stays there.
    let on_plate = bodies.supports.is_none()
        && start
            .shapes
            .world_box(model)
            .is_some_and(|bounds| bounds.min.z <= SAME_MM);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            vulcan_prof::scope!(crate::CMD, "support.place_under");
            // A cancelled job's error is dropped with it.
            let stopped = |_| refusal("Stopped.".to_owned());
            let bodies = if on_plate {
                let base = Base {
                    lift_mm: 0.0,
                    raft: Raft::None,
                    ..starting_base()
                };
                Arc::new(Bodies {
                    supports: Some(Supports {
                        set: Arc::new(empty_set(base)),
                        placement: DAffine3::IDENTITY,
                    }),
                    ..(*bodies).clone()
                })
            } else {
                bodies
            };
            // The places are searched in the coordinates of the description, which a model
            // without supports gets raised by the lift that its first support gives it.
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
            let parts = model_parts(&there, lift, &surfaces, task).map_err(stopped)?;
            let mut adds = Vec::new();
            // Why the first place that was tried takes no support.
            let mut why = None;
            for (done, &at) in places.iter().enumerate() {
                task.set_progress(done as f32 / places.len() as f32);
                let Some(spot) = underside(&parts, to_there.transform_point3(at)) else {
                    continue;
                };
                let values = ParamValues::from([
                    (name("spot"), spot_value(spot)),
                    (name("type"), Value::Text(wanted.clone())),
                ]);
                let item = edits_ty
                    .new_item(&name("add"), &values, &[])
                    .map_err(CommandError::Params)?;
                // Tips do not stand in each other's way, so each is tried by itself.
                let tried = try_edit(&bodies, &item, &types, &surfaces, task).map_err(stopped)?;
                match tried {
                    Ok(_) => adds.push(("add", item.values)),
                    Err(reason) => why = why.or(Some(reason)),
                }
            }
            let of = places.len();
            let lost = of - adds.len();
            if adds.is_empty() {
                let why = why.unwrap_or_else(|| message(NOTHING_DOWN));
                return Err(CommandError::Failed(why));
            }
            let finish: JobFinish = Box::new(move |context| {
                if lost > 0 {
                    context.say(not_held(lost, of));
                }
                // The step that the edits follow would else raise a model that stands.
                push_edits(context, model, adds, copied, on_plate)
            });
            Ok(finish)
        }),
    })
}

/// Registers the command `support.place_under`.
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
    let settings = vec![
        reference("model", "Model", "The model; empty for the selected one."),
        setting(
            "at",
            "Places",
            places,
            None,
            "Where the model is to be held, on the plate.",
        ),
        setting(
            "type",
            "Support type",
            wanted,
            Some(Value::Text(String::new())),
            "Empty for the model's last one.",
        ),
    ];
    let library = SharedLibrary::clone(library);
    let surfaces: Arc<SurfaceCache> = Arc::default();
    let command = CommandDef::job(
        command_id("support.place_under"),
        "Support",
        move |job, params| start(job, params, &library, &surfaces),
    );
    registrar.command(command.with_params(schema(settings)).internal())
}
