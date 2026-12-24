// SPDX-License-Identifier: AGPL-3.0-only
//! Laying a model on a face and dropping models to the plate. Both read the bodies as they are
//! drawn and write plain numbers into the placement settings.

use std::collections::BTreeMap;

use glam::{DAffine3, DMat3, DQuat, DVec3};
use vulcan_geom::placed_bounds;
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::{ObjectId, ParamDef, ParamType, ParamValues, Value};

use super::object::{NOTHING, chosen, reference, refusal, topmost};
use super::place::{self, Motion, Transform, models_under};
use super::{given_ref, is_kind, name, parts_of, setting};
use crate::{CommandContext, CommandError};

pub(super) const NO_DIRECTION: &str = "object.direction_empty";

/// The height of the lowest point of `node` and everything that moves with it after `by`, or
/// `None` when there is nothing to measure.
fn lowest(
    context: &CommandContext<'_>,
    node: ObjectId,
    by: DAffine3,
) -> Result<Option<f64>, CommandError> {
    let session = context.session();
    let models = models_under(session.editor().document(), &[node]);
    let parts = parts_of(context.shapes(), &models, |model| {
        session.shown().get(&model).copied()
    })?;
    Ok(parts
        .iter()
        .filter_map(|(mesh, placement)| placed_bounds(mesh, &(by * *placement)))
        .map(|bounds| bounds.min.z)
        .reduce(f64::min))
}

/// The frame of `model` as it is drawn: after its shown step, else after its last one.
fn drawn_frame(context: &CommandContext<'_>, model: ObjectId) -> DAffine3 {
    let session = context.session();
    let steps = scene::steps_of(session.editor().document(), model);
    let next = session
        .shown()
        .get(&model)
        .and_then(|&shown| steps.iter().skip_while(|&&step| step != shown).nth(1));
    match next {
        Some(&next) => context.shapes().frame_before(model, next),
        None => context.shapes().end_frame(model),
    }
}

/// The settings of `object.lay_flat`.
pub(super) fn lay_flat_settings() -> Vec<ParamDef> {
    vec![
        reference("object", "Object", "Empty for what was selected last."),
        setting(
            "direction",
            "Direction",
            ParamType::Point3,
            None,
            "The direction to turn down, in the model's own coordinates.",
        ),
    ]
}

/// Turns the direction down by the smallest turn that does so and drops the model to the plate.
pub(super) fn lay_flat(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let session = context.session();
    let document = session.editor().document();
    let model = given_ref(params, "object")
        .or_else(|| session.selection().primary())
        .filter(|&id| {
            document
                .object(id)
                .is_some_and(|object| is_kind(object, MODEL))
        })
        .ok_or_else(|| refusal(NOTHING))?;
    let Some(&Value::Point3(direction)) = params.get(&name("direction")) else {
        return Err(refusal(NO_DIRECTION));
    };
    // A normal goes with the inverse transpose, which keeps it upright on a scaled face.
    let frame = drawn_frame(context, model);
    let normal = (frame.matrix3.inverse().transpose() * direction).normalize_or_zero();
    if normal == DVec3::ZERO {
        return Err(refusal(NO_DIRECTION));
    }
    let turn = DMat3::from_quat(DQuat::from_rotation_arc(normal, DVec3::NEG_Z));
    let now = place::placed_now(context, model);
    let centre = now.carried.transform_point3(now.at + now.moved);
    let about = DAffine3::from_translation(centre)
        * DAffine3::from_mat3(turn)
        * DAffine3::from_translation(-centre);
    let height = lowest(context, model, about)?.unwrap_or(0.0);
    let motion = Motion {
        turn,
        centre: Some(centre),
        shift: DVec3::new(0.0, 0.0, -height),
    };
    place::transform(
        context,
        &[model],
        &Transform::Each(BTreeMap::from([(model, motion)])),
    )
}

/// Sets the height of each chosen node so that its lowest point is on the plate. A group moves as
/// one piece.
pub(super) fn drop_to_plate(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let top = topmost(context.session().editor().document(), &nodes);
    let mut motions = BTreeMap::new();
    for &node in &top {
        if let Some(height) = lowest(context, node, DAffine3::IDENTITY)? {
            let motion = Motion {
                turn: DMat3::IDENTITY,
                centre: None,
                shift: DVec3::new(0.0, 0.0, -height),
            };
            motions.insert(node, motion);
        }
    }
    place::transform(context, &top, &Transform::Each(motions))
}
