// SPDX-License-Identifier: AGPL-3.0-only
//! Painting, filling and clearing the painted area of a step.

use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, SKIN};
use vulcan_graph::{Document, Item, ObjectId, ParamDef, ParamValues, Value};

use super::{
    NO_STEP, command, given, items_of, kind_id, model_of, model_setting, new_item, refusal,
    required,
};
use crate::objects::reference;
use crate::steps::add_step;
use crate::{CommandContext, CommandError, Registrar, RegistryError};

fn is_skin(document: &Document, step: ObjectId) -> bool {
    document
        .object(step)
        .is_some_and(|step| step.kind().to_string() == SKIN)
}

/// Whether `step` is a step of `model` that holds a painted area.
fn paintable(document: &Document, model: ObjectId, step: ObjectId) -> bool {
    let value = document
        .object(step)
        .and_then(|step| step.value(&name("paint")));
    matches!(value, Some(Value::Items(_))) && scene::steps_of(document, model).contains(&step)
}

/// Whether `new` is the stroke `last` with the pointer drawn further: the same brush over the same
/// places and more. Taking its place then paints what both would.
fn grows(last: &Item, new: &Item) -> bool {
    let same = |id: &str| last.values.get(&name(id)) == new.values.get(&name(id));
    let spots = |item: &Item| match item.values.get(&name("spots")) {
        Some(Value::List(spots)) => spots.clone(),
        _ => Vec::new(),
    };
    last.on
        && last.kind.as_str() == "stroke"
        && new.kind == last.kind
        && same("size")
        && same("erase")
        && spots(new).starts_with(&spots(last))
}

/// Puts an item of the kind `kind` on the painted area of the step the run names, else of the
/// model's last Skin step, else of a new one. A Skin step that had no paint takes the painted area
/// as its place.
fn put(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
    kind: &str,
) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let document = context.session().editor().document();
    let step = match given(params, "step") {
        Some(step) if paintable(document, model, step) => Some(step),
        Some(_) => return Err(refusal(NO_STEP)),
        None => scene::steps_of(document, model)
            .into_iter()
            .rfind(|&step| is_skin(document, step)),
    };
    let mut items = step.map_or_else(Vec::new, |step| items_of(document, step, "paint"));
    // Skin and Supports steps hold the same painted area.
    let item = new_item(context, SKIN, "paint", kind, params, &items)?;
    let painted = items.is_empty() && step.is_none_or(|step| is_skin(document, step));
    match items.last_mut().filter(|last| grows(last, &item)) {
        Some(last) => {
            let spots = item.values[&name("spots")].clone();
            last.values.insert(name("spots"), spots);
        }
        None => items.push(item),
    }
    let mut values = ParamValues::from([(name("paint"), Value::Items(items))]);
    if painted {
        values.insert(name("where"), Value::Choice("painted".to_owned()));
    }
    match step {
        Some(step) => context.edit(|edit| {
            for (setting, value) in values {
                edit.set(step, &setting, value)?;
            }
            Ok(())
        }),
        None => add_step(context, model, &kind_id(SKIN), values, None, |_, _| Ok(())),
    }
}

fn paint(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    put(context, params, "stroke")
}

fn fill(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    put(context, params, "fill")
}

fn clear_paint(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let document = context.session().editor().document();
    let step = given(params, "step")
        .filter(|&step| paintable(document, model, step))
        .ok_or_else(|| refusal(NO_STEP))?;
    context.edit(|edit| Ok(edit.set(step, &name("paint"), Value::Items(Vec::new()))?))
}

/// Registers the commands of painted areas, a new stroke with the settings `stroke` and a new fill
/// with the settings `fill_settings`.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    stroke: Vec<ParamDef>,
    fill_settings: Vec<ParamDef>,
) -> Result<(), RegistryError> {
    let painting = |own: Vec<ParamDef>| {
        let step = "The step; empty for the last Skin step.";
        let mut settings = vec![model_setting(), reference("step", "Step", step)];
        settings.extend(own);
        settings
    };
    let clearing = vec![
        model_setting(),
        required("step", "Step", "The step with the painted area."),
    ];
    registrar.command(command("shape.paint", "Paint", paint, painting(stroke)).internal())?;
    registrar.command(command("shape.fill", "Fill", fill, painting(fill_settings)).internal())?;
    registrar.command(command("shape.clear_paint", "Clear", clear_paint, clearing).internal())
}
