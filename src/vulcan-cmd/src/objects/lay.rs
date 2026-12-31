// SPDX-License-Identifier: AGPL-3.0-only
//! Laying a model on a face and dropping models to the plate. Both read the bodies as they are
//! drawn and write plain numbers into the placement settings.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DAffine3, DMat3, DQuat, DVec3};
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::{BodyRole, ObjectId, ParamDef, ParamType, ParamValues, Value};

use super::object::{NOTHING, chosen, reference, refusal, topmost};
use super::place::{self, Motion, Transform, models_under};
use super::{given_ref, is_attached, is_kind, name, setting};
use crate::{CommandContext, CommandError};

pub(super) const NO_DIRECTION: &str = "object.direction_empty";
pub(super) const HOLES_CHANGED: &str = "object.lay_holes_changed";

/// How high the lowest model under `node` hangs, after `by`, over the height it comes to rest at:
/// the plate, or where its supports lift it to. `None` when there is nothing to measure. Supports
/// are made again for a moved model, so where they stand now says nothing.
pub(super) fn lowest(
    context: &CommandContext<'_>,
    node: ObjectId,
    by: DAffine3,
) -> Result<Option<f64>, CommandError> {
    let session = context.session();
    let mut lowest: Option<f64> = None;
    for model in models_under(session.editor().document(), &[node]) {
        let bodies = context
            .shapes()
            .bodies(model, session.shown().get(&model).copied())
            .map_err(CommandError::Failed)?;
        let rest_mm = place::lift_mm(session, model);
        lowest = bodies
            .bodies
            .iter()
            .filter(|body| body.role == BodyRole::Part)
            .filter_map(|body| context.shapes().bounds(&body.mesh, &(by * body.placement)))
            .map(|bounds| bounds.min.z - rest_mm)
            .chain(lowest)
            .reduce(f64::min);
    }
    Ok(lowest)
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

/// Turns the direction down by the smallest turn that does so and drops the model to the plate,
/// or to the height its supports lift it to.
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
    lay_down(context, model, direction)
}

/// Turns `direction`, in the own coordinates of `model`, down and drops the model.
pub(crate) fn lay_down(
    context: &mut CommandContext<'_>,
    model: ObjectId,
    direction: DVec3,
) -> Result<(), CommandError> {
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
    let motions = BTreeMap::from([(model, motion)]);
    place::transform(context, &[model], &[model], &Transform::Each(motions))
}

/// How far a node may be from the height it rests at and still count as standing there,
/// millimetres.
const RESTS_MM: f64 = 0.01;

/// Whether the height of `node` is its own to set: a tool is not dropped by itself, and an
/// attached model stays on its place.
fn has_own_height(
    context: &CommandContext<'_>,
    tools: &BTreeSet<ObjectId>,
    node: ObjectId,
) -> bool {
    let document = context.session().editor().document();
    let models = models_under(document, &[node]);
    let tool = !models.is_empty() && models.iter().all(|model| tools.contains(model));
    !tool && !is_attached(document, node)
}

/// Those of `nodes` that stand where they come to rest.
pub(super) fn resting(
    context: &CommandContext<'_>,
    nodes: &[ObjectId],
) -> Result<BTreeSet<ObjectId>, CommandError> {
    let tools = context.shapes().tools();
    let mut resting = BTreeSet::new();
    for &node in nodes {
        if has_own_height(context, &tools, node)
            && lowest(context, node, DAffine3::IDENTITY)?
                .is_some_and(|height| height.abs() <= RESTS_MM)
        {
            resting.insert(node);
        }
    }
    Ok(resting)
}

/// Sets the height of each chosen node so that its lowest point is on the plate, or at the height
/// its supports lift it to. A group moves as one piece. A tool is not dropped by itself, and an
/// attached model stays on its place.
pub(super) fn drop_to_plate(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let tools = context.shapes().tools();
    let mut top = topmost(context.session().editor().document(), &nodes);
    top.retain(|&node| has_own_height(context, &tools, node));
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
    place::transform(context, &top, &[], &Transform::Each(motions))
}
