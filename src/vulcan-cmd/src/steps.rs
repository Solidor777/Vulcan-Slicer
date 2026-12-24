// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that work on the steps of a model and on the nodes of the graph.

use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::{
    Document, KindId, KindSchema, Message, ObjectId, ParamDef, ParamSchema, ParamType, ParamValues,
    QualifiedName, Value,
};

use crate::{CommandContext, CommandError, MessageDef, Registrar, RegistryError, Session};

mod graph;
mod step;
#[cfg(test)]
mod tests;

pub use graph::GraphMod;
pub use step::StepMod;
pub(crate) use step::{remove, rename, step_kinds};

/// The definition of one command setting; one without a default must be given.
fn def(id: &str, label: &str, ty: ParamType, default: Option<Value>, help: &str) -> ParamDef {
    ParamDef {
        name: name(id),
        label: label.to_owned(),
        ty,
        default,
        help: help.to_owned(),
    }
}

/// An optional link to any record.
fn link(id: &str, label: &str, help: &str) -> ParamDef {
    let ty = ParamType::Ref {
        kinds: Vec::new(),
        optional: true,
    };
    def(id, label, ty, Some(Value::Ref(None)), help)
}

/// A required list of records.
fn links(id: &str, label: &str, help: &str) -> ParamDef {
    let ty = ParamType::RefList { kinds: Vec::new() };
    def(id, label, ty, None, help)
}

/// A required line of text.
fn text(id: &str, label: &str, help: &str) -> ParamDef {
    let ty = ParamType::Text {
        multiline: false,
        max_chars: 255,
    };
    def(id, label, ty, None, help)
}

fn schema(defs: Vec<ParamDef>) -> ParamSchema {
    ParamSchema::new(defs)
        .expect("a built-in command schema is valid")
        .grouped_as_options()
}

/// Registers the record kind `kind`. Settings without groups of their own go into one group.
pub(crate) fn register_kind(
    registrar: &mut Registrar<'_>,
    kind: &KindSchema,
) -> Result<(), RegistryError> {
    let mut params = kind.params.clone();
    if params.groups().is_empty() {
        params = params.grouped_as_options();
    }
    registrar.kind(KindSchema {
        id: kind.id.clone(),
        label: kind.label.clone(),
        params,
    })
}

/// Registers each of `texts`, a message key with its English text.
pub(crate) fn register_messages(
    registrar: &mut Registrar<'_>,
    texts: &[(&str, &str)],
) -> Result<(), RegistryError> {
    for (key, english) in texts {
        let key = QualifiedName::parse(key).expect("a built-in message key is valid");
        registrar.message(MessageDef::new(key, english))?;
    }
    Ok(())
}

/// The refusal with the message `key`.
fn refused(key: &str) -> CommandError {
    CommandError::Failed(Message::parse(key).expect("a built-in message key is valid"))
}

/// The record the setting `id` names, when it names one.
fn reference(params: &ParamValues, id: &str) -> Option<ObjectId> {
    match params.get(&name(id)) {
        Some(Value::Ref(target)) => *target,
        _ => None,
    }
}

/// The records the setting `id` names.
fn references<'a>(params: &'a ParamValues, id: &str) -> &'a [ObjectId] {
    match params.get(&name(id)) {
        Some(Value::RefList(targets)) => targets,
        _ => &[],
    }
}

/// The text of the setting `id`.
fn text_of<'a>(params: &'a ParamValues, id: &str) -> &'a str {
    match params.get(&name(id)) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

/// The schema of the record `id`.
fn kind_of<'a>(context: &'a CommandContext<'_>, id: ObjectId) -> Option<&'a KindSchema> {
    let editor = context.session().editor();
    let object = editor.document().object(id)?;
    editor.catalog().kind(object.kind())
}

/// Whether records of this kind are steps: every step, and nothing else, can be switched on.
fn is_step_kind(kind: &KindSchema) -> bool {
    kind.params.get(&name("on")).is_some()
}

fn is_model(document: &Document, id: ObjectId) -> bool {
    let model = KindId::parse(MODEL).expect("a built-in kind id is valid");
    document
        .object(id)
        .is_some_and(|object| *object.kind() == model)
}

/// The model the setting `model` names, else the selected one.
fn model_of_params(session: &Session, params: &ParamValues) -> Result<ObjectId, CommandError> {
    let document = session.editor().document();
    reference(params, "model")
        .or_else(|| session.selection().primary())
        .filter(|&id| is_model(document, id))
        .ok_or_else(|| refused("step.no_model"))
}

/// The model whose steps hold `step`: the selected one when it does, else the first.
fn model_of_step(session: &Session, step: ObjectId) -> Result<ObjectId, CommandError> {
    let document = session.editor().document();
    let selected = session.selection().primary();
    selected
        .into_iter()
        .chain(document.objects().map(|object| object.id()))
        .filter(|&id| is_model(document, id))
        .find(|&id| scene::steps_of(document, id).contains(&step))
        .ok_or_else(|| refused("step.not_in_model"))
}
