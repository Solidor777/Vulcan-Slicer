// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that act on the history, the selection and the models and groups of a project.
//!
//! A mod registers ids in one namespace only, so there is one mod per namespace: [`EditMod`],
//! [`HistoryMod`], [`SelectMod`] and [`ObjectMod`].

mod arrange;
mod attach;
mod copy;
mod edit;
mod lay;
mod object;
mod place;
mod select;
#[cfg(test)]
mod tests;

pub(crate) use arrange::arrange_command;
pub(crate) use attach::{least_turn, optional};
pub(crate) use copy::{copy_model, model_boxes, places, plate_size};
pub use edit::{EditMod, HistoryMod};
pub(crate) use lay::lay_down;
pub use object::ObjectMod;
pub(crate) use object::check_colour;
pub(crate) use object::{Removal, free_offset, reference};
pub(crate) use place::{FACTORS, before_supports, is_live};
pub use place::{PlaceFrame, PlaceTarget, Placed, Record, common_centre, place_target, placed};
pub use select::SelectMod;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::Mesh;
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, BOOLEAN, GROUP, MODEL};
use vulcan_graph::{Document, Object, ObjectId, ParamValues, Value};

use crate::command::{command_id, schema, setting};
use crate::{CommandError, Shapes};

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

/// Whether `node` is held on a place of its parent: the parent is a model and the attachment is
/// on.
pub(crate) fn is_attached(document: &Document, node: ObjectId) -> bool {
    let held = document
        .object(node)
        .and_then(|object| object.value(&name("attach")))
        .is_some_and(
            |value| matches!(value, Value::Items(items) if items.iter().any(|item| item.on)),
        );
    held && link(document, node, "parent")
        .and_then(|parent| document.object(parent))
        .is_some_and(|parent| is_kind(parent, MODEL))
}

/// The node at the top of the parents of `node`.
fn root(document: &Document, node: ObjectId) -> ObjectId {
    std::iter::successors(Some(node), |&id| link(document, id, "parent"))
        .last()
        .unwrap_or(node)
}

/// The models that have a Boolean step that is on and names `tool`.
fn users(document: &Document, tool: ObjectId) -> impl Iterator<Item = ObjectId> + '_ {
    let names = move |step: ObjectId| {
        document.object(step).is_some_and(|object| {
            is_kind(object, BOOLEAN) && object.value(&name("on")) != Some(&Value::Bool(false))
        }) && link(document, step, "with") == Some(tool)
    };
    document
        .objects()
        .filter(|object| is_kind(object, MODEL))
        .map(Object::id)
        .filter(move |&model| scene::steps_of(document, model).into_iter().any(names))
}

/// The first of the [`users`] of `tool`.
fn first_user(document: &Document, tool: ObjectId) -> Option<ObjectId> {
    users(document, tool).next()
}

/// The highest nodes that hold nothing but `tools`, each with the model it stands still relative
/// to: the first that uses one of them, followed past users that are tools themselves. A node under
/// a parent is listed only when it stands under the same top node as that model.
fn followers(document: &Document, tools: &BTreeSet<ObjectId>) -> BTreeMap<ObjectId, ObjectId> {
    let mut followers = BTreeMap::new();
    for &tool in tools {
        let only_tools = |&node: &ObjectId| {
            let models = place::models_under(document, &[node]);
            models.iter().all(|model| tools.contains(model))
        };
        let Some(node) = std::iter::successors(Some(tool), |&id| link(document, id, "parent"))
            .take_while(only_tools)
            .last()
        else {
            continue;
        };
        let user = std::iter::successors(first_user(document, tool), |&user| {
            first_user(document, user).filter(|_| tools.contains(&user))
        })
        .last();
        if let Some(user) = user
            && match link(document, node, "parent") {
                None => root(document, user) != node,
                Some(_) => root(document, user) == root(document, node),
            }
        {
            followers.entry(node).or_insert(user);
        }
    }
    followers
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
