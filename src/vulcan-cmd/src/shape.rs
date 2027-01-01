// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that change the shape of a model: with another model, with a plane, with drain
//! holes and with painted areas, and the one that confirms a place on a surface.

mod combine;
mod cut;
mod fill;
mod holes;
mod paint;
mod places;
#[cfg(test)]
mod tests;
mod vent;

pub(crate) use cut::{SpareModel, spare_of};
pub(crate) use holes::{Plugs, step_after_hollow};

use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, HOLES, MODEL, SKIN};
use vulcan_graph::step::StepTypes;
use vulcan_graph::{
    Catalog, Document, Item, KindId, Message, ObjectId, ParamDef, ParamType, ParamValues,
    QualifiedName, Value,
};

use crate::command::{command_id, schema, setting};
use crate::objects::reference;
use crate::{
    CommandContext, CommandDef, CommandError, MessageDef, Mod, Registrar, RegistryError, Session,
};

const NO_MODEL: &str = "shape.no_model";
const NO_STEP: &str = "shape.no_step";
const NO_SHAPE: &str = "shape.no_shape";
const NO_CUT: &str = "shape.no_cut";
const NO_DIRECTION: &str = "shape.direction_empty";

const NO_ITEM: &str = "shape.no_item";
const CHANGED: &str = "shape.changed";
/// The message of [`ObjectMod`](crate::objects::ObjectMod) for a model that is not attached.
const NOT_ATTACHED: &str = "object.not_attached";

const JOINED: &str = "shape.joined";
const SUBTRACTED: &str = "shape.subtracted";
const INTERSECTED: &str = "shape.intersected";

const TEXTS: [(&str, &str); 10] = [
    (NO_MODEL, "Select a model first."),
    (NO_STEP, "That step is not part of this model."),
    (NO_SHAPE, "This model has no shape yet."),
    (NO_CUT, "This model has no cut."),
    (NO_DIRECTION, "A direction needs a length above zero."),
    (NO_ITEM, "That item is not part of this step."),
    (CHANGED, "The model changed while the place was looked for."),
    (JOINED, "{kept} is kept, and {other} is joined to it."),
    (SUBTRACTED, "{kept} is kept, and {other} is cut out of it."),
    (INTERSECTED, "{kept} is kept where {other} overlaps it."),
];

/// The refusal with the message `key`.
fn refusal(key: &str) -> CommandError {
    let key = QualifiedName::parse(key).expect("a built-in message key is valid");
    CommandError::Failed(Message::new(key))
}

fn is_model(document: &Document, id: ObjectId) -> bool {
    document
        .object(id)
        .is_some_and(|object| object.kind().to_string() == MODEL)
}

/// The record the setting `id` of a run names, if any.
fn given(params: &ParamValues, id: &str) -> Option<ObjectId> {
    match params.get(&name(id)) {
        Some(Value::Ref(target)) => *target,
        _ => None,
    }
}

/// The model the setting `id` names.
fn named_model(
    context: &CommandContext<'_>,
    params: &ParamValues,
    id: &str,
) -> Result<ObjectId, CommandError> {
    let document = context.session().editor().document();
    given(params, id)
        .filter(|&model| is_model(document, model))
        .ok_or_else(|| refusal(NO_MODEL))
}

/// The model the setting `model` names, else the object selected last.
fn model_of(context: &CommandContext<'_>, params: &ParamValues) -> Result<ObjectId, CommandError> {
    chosen_model(context.session(), params)
}

/// [`model_of`] for a run that has the session only.
fn chosen_model(session: &Session, params: &ParamValues) -> Result<ObjectId, CommandError> {
    given(params, "model")
        .or_else(|| session.selection().primary())
        .filter(|&model| is_model(session.editor().document(), model))
        .ok_or_else(|| refusal(NO_MODEL))
}

/// The step the setting `step` names, which is a step of the kind `kind` of `model`.
fn step_of(
    context: &CommandContext<'_>,
    params: &ParamValues,
    model: ObjectId,
    kind: &str,
) -> Result<ObjectId, CommandError> {
    let document = context.session().editor().document();
    let chain = scene::steps_of(document, model);
    given(params, "step")
        .filter(|&step| {
            chain.contains(&step)
                && document
                    .object(step)
                    .is_some_and(|object| object.kind().to_string() == kind)
        })
        .ok_or_else(|| refusal(NO_STEP))
}

fn kind_id(text: &str) -> KindId {
    KindId::parse(text).expect("a built-in kind id is valid")
}

/// The items the setting `setting` of the record `id` holds.
fn items_of(document: &Document, id: ObjectId, setting: &str) -> Vec<Item> {
    match document
        .object(id)
        .and_then(|object| object.value(&name(setting)))
    {
        Some(Value::Items(items)) => items.clone(),
        _ => Vec::new(),
    }
}

/// The type of the setting `setting` of the step kind `step`, which holds items.
fn items_type<'a>(catalog: &'a Catalog, step: &str, setting: &str) -> &'a ParamType {
    let kind = catalog.kind(&kind_id(step)).expect("a built-in step kind");
    let def = kind.params.get(&name(setting));
    &def.expect("a setting of the step").ty
}

/// The settings of an item of the kind `item` of that setting.
fn item_settings(catalog: &Catalog, step: &str, setting: &str, item: &str) -> Vec<ParamDef> {
    let ParamType::Items { kinds, .. } = items_type(catalog, step, setting) else {
        unreachable!("the setting holds items");
    };
    let kind = kinds.iter().find(|kind| kind.id.as_str() == item);
    kind.expect("a kind of item").params.defs().to_vec()
}

/// A new item of the kind `item` for the list `items`, with the values the run gives for its
/// settings.
fn new_item(
    context: &CommandContext<'_>,
    step: &str,
    setting: &str,
    item: &str,
    params: &ParamValues,
    items: &[Item],
) -> Result<Item, CommandError> {
    let catalog = context.session().editor().catalog();
    let given = item_settings(catalog, step, setting, item)
        .into_iter()
        .filter_map(|def| Some((def.name.clone(), params.get(&def.name)?.clone())))
        .collect();
    items_type(catalog, step, setting)
        .new_item(&name(item), &given, items)
        .map_err(CommandError::Params)
}

fn model_setting() -> ParamDef {
    reference("model", "Model", "The model; empty for the selected one.")
}

/// A link to a record that the run has to give.
fn required(id: &str, label: &str, help: &str) -> ParamDef {
    let ty = ParamType::Ref {
        kinds: Vec::new(),
        optional: false,
    };
    setting(id, label, ty, None, help)
}

/// One shape command.
fn command(
    id: &str,
    label: &str,
    run: fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError>,
    settings: Vec<ParamDef>,
) -> CommandDef {
    CommandDef::new(command_id(id), label, run).with_params(schema(settings))
}

/// The commands that join, subtract, intersect, cut, drill and paint models.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShapeMod;

impl Mod for ShapeMod {
    fn namespace(&self) -> &str {
        "shape"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        for (key, english) in TEXTS {
            let key = QualifiedName::parse(key).expect("a built-in message key is valid");
            registrar.message(MessageDef::new(key, english))?;
        }
        let mut types = StepTypes::new();
        vulcan_ops::register(&mut types);
        let mut catalog = Catalog::default();
        types
            .add_kinds(&mut catalog)
            .map_err(RegistryError::Catalog)?;
        let item = |step, setting, item| item_settings(&catalog, step, setting, item);
        combine::register(registrar)?;
        cut::register(registrar)?;
        holes::register(registrar, item(HOLES, "holes", "hole"))?;
        paint::register(
            registrar,
            item(SKIN, "paint", "stroke"),
            item(SKIN, "paint", "fill"),
        )?;
        fill::register(registrar)?;
        vent::register(registrar)?;
        places::register(registrar)
    }
}
