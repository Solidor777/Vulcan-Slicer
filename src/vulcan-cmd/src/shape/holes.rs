// SPDX-License-Identifier: AGPL-3.0-only
//! Adding drain holes and making their plugs, which are one model beside the part.

use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, HOLES};
use vulcan_graph::{Item, ParamDef, ParamType, ParamValues, Value};

use super::cut::SpareModel;
use super::{
    NO_ITEM, command, items_of, kind_id, model_of, model_setting, new_item, refusal, required,
    step_of,
};
use crate::command::setting;
use crate::objects::Removal;
use crate::steps::add_step;
use crate::{CommandContext, CommandError, Registrar, RegistryError};

/// What the name of the model of the plugs ends with.
const PLUGS: &str = "plugs";

fn plugged(item: &Item) -> bool {
    item.values.get(&name("plug")) == Some(&Value::Bool(true))
}

/// Adds a hole to the last Drain holes step before the supports, which is added when there is none.
fn add_hole(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let document = context.session().editor().document();
    let chain = scene::steps_of(document, model);
    let end = scene::shape_end(document, model);
    let before = chain.iter().position(|&id| Some(id) == end);
    let step = chain[..before.map_or(0, |at| at + 1)]
        .iter()
        .rfind(|&&id| {
            document
                .object(id)
                .is_some_and(|step| step.kind().to_string() == HOLES)
        })
        .copied();
    let mut items = step.map_or_else(Vec::new, |step| items_of(document, step, "holes"));
    let hole = new_item(context, HOLES, "holes", "hole", params, &items)?;
    let plug = plugged(&hole);
    items.push(hole);
    let has_plugs = step.is_some_and(|step| !scene::other_models(document, step).is_empty());
    let plugs = (plug && !has_plugs)
        .then(|| SpareModel::of(context, model, PLUGS))
        .transpose()?;
    let holes = Value::Items(items);
    match step {
        Some(step) => context.edit(|edit| {
            edit.set(step, &name("holes"), holes)?;
            plugs.map_or(Ok(()), |plugs| plugs.make(edit, step))
        }),
        None => {
            let values = ParamValues::from([(name("holes"), holes)]);
            add_step(
                context,
                model,
                &kind_id(HOLES),
                values,
                None,
                |edit, step| plugs.map_or(Ok(()), |plugs| plugs.make(edit, step)),
            )
        }
    }
}

/// Sets whether a hole has a plug. The first plug makes the model of the plugs, and the last one
/// that goes deletes it.
fn set_plug(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let step = step_of(context, params, model, HOLES)?;
    let on = params.get(&name("on")) == Some(&Value::Bool(true));
    let document = context.session().editor().document();
    let mut items = items_of(document, step, "holes");
    let hole = items
        .iter_mut()
        .find(|item| params.get(&name("item")) == Some(&Value::Int(i64::from(item.number))))
        .ok_or_else(|| refusal(NO_ITEM))?;
    hole.values.insert(name("plug"), Value::Bool(on));
    let others = scene::other_models(document, step);
    let (mut made, mut removed) = (None, None);
    if on && others.is_empty() {
        made = Some(SpareModel::of(context, model, PLUGS)?);
    } else if !on && !others.is_empty() && !items.iter().any(plugged) {
        removed = Some(Removal::of(context, others));
    }
    context.edit(|edit| {
        edit.set(step, &name("holes"), Value::Items(items))?;
        if let Some(removed) = removed {
            removed.apply(edit)?;
        }
        made.map_or(Ok(()), |plugs| plugs.make(edit, step))
    })
}

/// Registers the commands of the Drain holes step, a new hole with the settings `hole`.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    hole: Vec<ParamDef>,
) -> Result<(), RegistryError> {
    let mut adding = vec![model_setting()];
    adding.extend(hole);
    let item = ParamType::Int {
        min: 1,
        max: i64::MAX,
    };
    let plugging = vec![
        model_setting(),
        required("step", "Step", "The Drain holes step."),
        setting("item", "Item", item, None, "The number of the hole."),
        setting(
            "on",
            "On",
            ParamType::Bool,
            None,
            "Whether the hole has a plug.",
        ),
    ];
    registrar.command(command("shape.add_hole", "Add a hole", add_hole, adding).internal())?;
    registrar.command(command("shape.set_plug", "Make a plug", set_plug, plugging).internal())
}
