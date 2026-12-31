// SPDX-License-Identifier: AGPL-3.0-only
//! Attaching a model to a place on another one, and detaching it.

use glam::DMat3;
use vulcan_geom::Spot;
use vulcan_graph::frames::{attached_end, size_of, turn_of};
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::{
    Document, EditError, Item, ObjectId, ParamDef, ParamType, ParamValues, Transaction, Unit, Value,
};

use super::cutters::edit_keeping;
use super::object::{NOTHING, chosen, kept_offset, objects_setting, reference, refusal};
use super::place::models_under;
use super::{command_id, given_ref, is_attached, is_kind, link, name, schema, setting};
use crate::{CommandContext, CommandDef, CommandError, Registrar, RegistryError, Shapes};

pub(super) const ATTACHED: &str = "object.attached";
pub(super) const NOT_ATTACHED: &str = "object.not_attached";
pub(super) const NOT_A_MODEL: &str = "object.attach_to_model";

/// Stores `items` as where `model` is attached.
fn store(edit: &mut Transaction<'_>, model: ObjectId, items: Vec<Item>) -> Result<(), EditError> {
    edit.set(model, &name("attach"), Value::Items(items))
}

/// Takes the attachment of `model` away.
pub(super) fn let_go(edit: &mut Transaction<'_>, model: ObjectId) -> Result<(), EditError> {
    store(edit, model, Vec::new())
}

fn is_model(document: &Document, id: ObjectId) -> bool {
    document
        .object(id)
        .is_some_and(|object| is_kind(object, MODEL))
}

/// The model the setting `model` names, else the object selected last.
fn model_of(context: &CommandContext<'_>, params: &ParamValues) -> Result<ObjectId, CommandError> {
    let session = context.session();
    given_ref(params, "model")
        .or_else(|| session.selection().primary())
        .filter(|&id| is_model(session.editor().document(), id))
        .ok_or_else(|| refusal(NOTHING))
}

/// The turn about the parent's direction at `there`, in radians, with which `model` differs
/// least from how it stands.
pub(crate) fn least_turn(
    shapes: &dyn Shapes,
    model: ObjectId,
    parent: ObjectId,
    here: &Spot,
    there: &Spot,
) -> f64 {
    let now = shapes.end_frame(model).matrix3;
    let size = size_of(now);
    let parent_end = shapes.end_frame(parent);
    let unturned = attached_end(parent_end, there, here, size, 0.0, 0.0);
    let out = (parent_end.matrix3.inverse().transpose() * there.facing).normalize();
    // The turn from how the model stands to the unturned attachment. A further turn t about
    // `out` leaves the least rotation where the trace of R(out, t) times it is largest; by
    // Rodrigues' formula that trace is a cos t + b sin t plus a constant.
    let apart: DMat3 = turn_of(unturned.matrix3) * turn_of(now).transpose();
    let trace = apart.x_axis.x + apart.y_axis.y + apart.z_axis.z;
    let cosine = trace - out.dot(apart * out);
    let sine = out.cross(apart.x_axis).x + out.cross(apart.y_axis).y + out.cross(apart.z_axis).z;
    sine.atan2(cosine)
}

/// Makes the model a child of `to` and holds its place `here` on the place `there` of that one.
fn attach(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let document = context.session().editor().document();
    let parent = given_ref(params, "to")
        .filter(|&id| is_model(document, id))
        .ok_or_else(|| refusal(NOT_A_MODEL))?;
    scene::check_parent(document, model, Some(parent)).map_err(CommandError::Failed)?;
    let (Some(here), Some(there)) = (
        params.get(&name("here")).and_then(Value::as_spot),
        params.get(&name("there")).and_then(Value::as_spot),
    ) else {
        return Err(refusal(NOT_A_MODEL));
    };
    let turn = least_turn(context.shapes(), model, parent, &here, &there);
    let item = Item {
        number: 1,
        kind: name("point"),
        on: true,
        values: ParamValues::from([
            (name("here"), params[&name("here")].clone()),
            (name("there"), params[&name("there")].clone()),
            (name("turn"), Value::rad(turn)),
            (name("distance"), Value::mm(0.0)),
        ]),
    };
    move_along(context, model, |edit| {
        edit.set(model, &name("parent"), Value::Ref(Some(parent)))?;
        store(edit, model, vec![item])
    })
}

/// Does `change`, which moves `model`, and takes the cutters of what moves along.
fn move_along(
    context: &mut CommandContext<'_>,
    model: ObjectId,
    change: impl FnOnce(&mut Transaction<'_>) -> Result<(), EditError>,
) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let meant = models_under(document, &[model]).into_iter().collect();
    edit_keeping(context, &meant, |edit| Ok(change(edit)?))
}

/// Changes the settings of the attachment that the run gives.
fn set_attach(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let document = context.session().editor().document();
    if !is_attached(document, model) {
        return Err(refusal(NOT_ATTACHED));
    }
    let Some(Value::Items(items)) = document
        .object(model)
        .and_then(|object| object.value(&name("attach")))
    else {
        return Err(refusal(NOT_ATTACHED));
    };
    let mut items = items.clone();
    for id in ["here", "there", "turn", "distance"] {
        if let Some(Value::List(given)) = params.get(&name(id))
            && let Some(value) = given.first()
        {
            for item in &mut items {
                item.values.insert(name(id), value.clone());
            }
        }
    }
    move_along(context, model, |edit| store(edit, model, items))
}

/// Takes the attachment of each chosen model away. It stays where it is, with the same parent.
fn detach(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let document = context.session().editor().document();
    let shapes = context.shapes();
    let held: Vec<(ObjectId, Value)> = nodes
        .into_iter()
        .filter(|&node| is_attached(document, node))
        .filter_map(|node| {
            let passed = shapes.passed_frame(link(document, node, "parent")?);
            Some((node, kept_offset(Some(passed), shapes.start_frame(node))))
        })
        .collect();
    if held.is_empty() {
        return Err(refusal(NOT_ATTACHED));
    }
    context.edit(|edit| {
        for (node, offset) in held {
            edit.set(node, &name("offset"), offset)?;
            let_go(edit, node)?;
        }
        Ok(())
    })
}

/// A setting that a run may leave out: none or one value.
pub(crate) fn optional(id: &str, label: &str, item: ParamType, help: &str) -> ParamDef {
    let ty = ParamType::List {
        item: Box::new(item),
        min_len: 0,
        max_len: 1,
    };
    setting(id, label, ty, Some(Value::List(Vec::new())), help)
}

/// Registers the commands of attaching.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let model = || {
        reference(
            "model",
            "Model",
            "The model that moves; empty for the selected one.",
        )
    };
    let here = "The place on the model.";
    let there = "The place on the other model.";
    let attach_settings = vec![
        model(),
        setting("here", "Place here", ParamType::Spot, None, here),
        reference("to", "To", "The model to attach to."),
        setting("there", "Place there", ParamType::Spot, None, there),
    ];
    let angle = ParamType::Number {
        unit: Unit::Radian,
        min: f64::MIN,
        max: f64::MAX,
    };
    let distance = ParamType::Number {
        unit: Unit::Millimetre,
        min: -100.0,
        max: 100.0,
    };
    let set_settings = vec![
        model(),
        optional("here", "Place here", ParamType::Spot, here),
        optional("there", "Place there", ParamType::Spot, there),
        optional(
            "turn",
            "Rotate",
            angle,
            "The rotation about the line through the two places.",
        ),
        optional(
            "distance",
            "Distance",
            distance,
            "The gap between the two places.",
        ),
    ];
    registrar.command(
        CommandDef::new(command_id("object.attach"), "Attach", attach)
            .with_params(schema(attach_settings))
            .internal(),
    )?;
    registrar.command(
        CommandDef::new(
            command_id("object.set_attach"),
            "Change the attachment",
            set_attach,
        )
        .with_params(schema(set_settings))
        .internal(),
    )?;
    registrar.command(
        CommandDef::new(command_id("object.detach"), "Detach", detach)
            .with_params(schema(vec![objects_setting()])),
    )
}
