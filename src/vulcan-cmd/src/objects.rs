// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that act on the history, the selection and the models and groups of a project.
//!
//! A mod registers ids in one namespace only, so there is one mod per namespace: [`EditMod`],
//! [`HistoryMod`], [`SelectMod`] and [`ObjectMod`].

mod arrange;
mod copy;
mod edit;
mod lay;
mod object;
mod place;
mod select;
#[cfg(test)]
mod tests;

pub(crate) use arrange::arrange_command;
pub use edit::{EditMod, HistoryMod};
pub use object::ObjectMod;
pub(crate) use object::check_colour;
pub(crate) use place::FACTORS;
pub use place::{PlaceFrame, PlaceTarget, Placed, Record, common_centre, place_target, placed};
pub use select::SelectMod;

use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::Mesh;
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{GROUP, MODEL};
use vulcan_graph::{
    Document, Object, ObjectId, ParamDef, ParamSchema, ParamType, ParamValues, Value,
};

use crate::{CommandError, CommandId, Shapes};

/// Every body of `models`, each at the step `at` names for its model or else at its last step, with
/// its placement on the plate.
fn parts_of(
    shapes: &dyn Shapes,
    models: &[ObjectId],
    at: impl Fn(ObjectId) -> Option<ObjectId>,
) -> Result<Vec<(Arc<Mesh>, DAffine3)>, CommandError> {
    let mut parts = Vec::new();
    for &model in models {
        let bodies = shapes
            .bodies(model, at(model))
            .map_err(CommandError::Failed)?;
        parts.extend(
            bodies
                .bodies
                .iter()
                .map(|body| (Arc::clone(&body.mesh), body.placement)),
        );
    }
    Ok(parts)
}

/// The command id `text`.
fn command_id(text: &str) -> CommandId {
    CommandId::parse(text).expect("a built-in command id is valid")
}

/// One command setting. Without a default the run has to give it.
fn setting(id: &str, label: &str, ty: ParamType, default: Option<Value>, help: &str) -> ParamDef {
    ParamDef {
        name: name(id),
        label: label.to_owned(),
        help: help.to_owned(),
        ty,
        default,
    }
}

/// The schema of a command's settings.
fn schema(defs: Vec<ParamDef>) -> ParamSchema {
    ParamSchema::new(defs)
        .expect("a built-in command schema is valid")
        .grouped_as_options()
}

/// Whether `object` is of the kind `kind`.
fn is_kind(object: &Object, kind: &str) -> bool {
    object.kind().name().to_string() == kind
}

/// Whether `id` is a model or a group of `document`.
fn is_node(document: &Document, id: ObjectId) -> bool {
    document
        .object(id)
        .is_some_and(|object| is_kind(object, MODEL) || is_kind(object, GROUP))
}

/// The record the reference setting `setting` of `id` points to.
fn link(document: &Document, id: ObjectId, setting: &str) -> Option<ObjectId> {
    match document.object(id)?.value(&name(setting))? {
        Value::Ref(target) => *target,
        _ => None,
    }
}

/// The reference a run gave as `setting`, if any.
fn given_ref(params: &ParamValues, setting: &str) -> Option<ObjectId> {
    match params.get(&name(setting)) {
        Some(Value::Ref(target)) => *target,
        _ => None,
    }
}

/// The objects a run gave as `objects`.
fn given_objects(params: &ParamValues) -> &[ObjectId] {
    match params.get(&name("objects")) {
        Some(Value::RefList(ids)) => ids,
        _ => &[],
    }
}
