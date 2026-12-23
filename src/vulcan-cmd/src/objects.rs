// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that act on the history, the selection and the models and groups of a project.
//!
//! A mod registers ids in one namespace only, so there is one mod per namespace: [`EditMod`],
//! [`HistoryMod`], [`SelectMod`] and [`ObjectMod`].

mod edit;
mod object;
mod place;
mod select;
#[cfg(test)]
mod tests;

pub use edit::{EditMod, HistoryMod};
pub use object::ObjectMod;
pub(crate) use place::FACTORS;
pub use place::{PlaceTarget, place_target};
pub use select::SelectMod;

use vulcan_graph::scene::{GROUP, MODEL};
use vulcan_graph::{
    Document, Object, ObjectId, ParamDef, ParamName, ParamSchema, ParamType, ParamValues, Value,
};

use crate::CommandId;

/// The command id `text`.
fn command_id(text: &str) -> CommandId {
    CommandId::parse(text).expect("a built-in command id is valid")
}

/// The parameter name `text`.
fn name(text: &str) -> ParamName {
    ParamName::new(text).expect("a built-in parameter name is valid")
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
