// SPDX-License-Identifier: AGPL-3.0-only
//! Joining, subtracting and intersecting a model with another one.

use glam::DVec3;
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::BOOLEAN;
use vulcan_graph::{
    ObjectId, ParamDef, ParamName, ParamType, ParamValues, Transaction, Unit, Value,
};

use super::{
    INTERSECTED, JOINED, NO_SHAPE, SUBTRACTED, command, kind_id, model_of, model_setting,
    named_model, refusal, required, step_of,
};
use crate::command::setting;
use crate::objects::{copy_model, free_offset};
use crate::problems::{message, title};
use crate::steps::{GraphMod, add_step};
use crate::{CommandContext, CommandError, Registrar, RegistryError};

/// The room between a printed copy of the other model and the box of this one, millimetres.
const BESIDE_MM: f64 = 5.0;

/// Refuses, inside the edit that made the link, when `step` reading `with` closes a loop.
fn check_loop(edit: &Transaction<'_>, with: ObjectId, step: ObjectId) -> Result<(), CommandError> {
    let input = ParamName::new("with").expect("a built-in name is valid");
    GraphMod::check_connect(edit.document(), with, step, &input).map_err(CommandError::Failed)
}

/// Adds a Boolean step that does `operation` with the model `with`.
fn combine(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
    operation: &str,
) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let with = named_model(context, params, "with")?;
    let mut values = ParamValues::from([
        (name("do"), Value::Choice(operation.to_owned())),
        (name("with"), Value::Ref(Some(with))),
    ]);
    if let Some(clearance) = params.get(&name("clearance")) {
        values.insert(name("clearance"), clearance.clone());
    }
    let kind = kind_id(BOOLEAN);
    add_step(context, model, &kind, values, None, |edit, step| {
        check_loop(edit, with, step)
    })?;
    let done = match operation {
        "join" => JOINED,
        "subtract" => SUBTRACTED,
        _ => INTERSECTED,
    };
    let document = context.session().editor().document();
    let named = |id| Value::Text(document.object(id).map_or_else(String::new, title));
    let said = message(done)
        .with_arg(name("kept"), named(model))
        .with_arg(name("other"), named(with));
    context.say(said);
    Ok(())
}

fn set_tool(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let step = step_of(context, params, model, BOOLEAN)?;
    let with = named_model(context, params, "with")?;
    context.edit(|edit| {
        edit.set(step, &name("with"), Value::Ref(Some(with)))?;
        check_loop(edit, with, step)
    })
}

/// Makes a linked copy of the model that the step reads and puts it beside this one, along X.
fn print_too(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let step = step_of(context, params, model, BOOLEAN)?;
    let document = context.session().editor().document();
    let other = match document
        .object(step)
        .and_then(|step| step.value(&name("with")))
    {
        Some(&Value::Ref(Some(other))) if document.object(other).is_some() => other,
        _ => return Err(refusal(super::NO_MODEL)),
    };
    let shapes = context.shapes();
    let (Some(own), Some(theirs)) = (shapes.world_box(model), shapes.world_box(other)) else {
        return Err(refusal(NO_SHAPE));
    };
    let shift = DVec3::new(own.max.x + BESIDE_MM - theirs.min.x, 0.0, 0.0);
    // An attached model would hold its copy on the same place, so the copy starts free where the
    // model starts.
    let offset = free_offset(shapes, document, other);
    let shift = shapes.start_frame(other).matrix3.inverse() * shift;
    context.edit(|edit| {
        let made = copy_model(edit, other, shift)?;
        if let Some(offset) = offset {
            edit.set(made, &name("attach"), Value::Items(Vec::new()))?;
            edit.set(made, &name("offset"), offset)?;
        }
        Ok(())
    })
}

fn join(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    combine(context, params, "join")
}

fn subtract(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    combine(context, params, "subtract")
}

fn intersect(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    combine(context, params, "intersect")
}

fn with_setting() -> ParamDef {
    required("with", "With", "The other model.")
}

/// Registers the commands of the Boolean step.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let pair = || vec![model_setting(), with_setting()];
    let clearance = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.0,
        max: 5.0,
    };
    let mut subtracting = pair();
    subtracting.push(setting(
        "clearance",
        "Clearance",
        clearance,
        Some(Value::mm(0.0)),
        "The gap left round the other model.",
    ));
    let of_step = || {
        vec![
            model_setting(),
            required("step", "Step", "The Boolean step."),
        ]
    };
    let mut retooled = of_step();
    retooled.push(with_setting());
    registrar.command(command("shape.join", "Join", join, pair()))?;
    registrar.command(command("shape.subtract", "Subtract", subtract, subtracting))?;
    registrar.command(command("shape.intersect", "Intersect", intersect, pair()))?;
    registrar
        .command(command("shape.set_tool", "Change other model", set_tool, retooled).internal())?;
    registrar.command(command("shape.print_too", "Print it too", print_too, of_step()).internal())
}
