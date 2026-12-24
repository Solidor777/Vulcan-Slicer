// SPDX-License-Identifier: AGPL-3.0-only
//! Copying models and groups, and taking a copy out of its set.

use glam::DVec3;
use vulcan_geom::{Box3, placed_bounds};
use vulcan_graph::copies::{self, CopySpot};
use vulcan_graph::scene::{self, GROUP};
use vulcan_graph::{
    Document, KindId, ObjectId, ParamDef, ParamType, ParamValues, Transaction, Value,
};

use super::object::{chosen, objects_setting, topmost};
use super::place::models_under;
use super::{is_kind, name, parts_of, setting};
use crate::{CommandContext, CommandError};

/// The room between a model and the copy to its right, millimetres.
const GAP_MM: f64 = 3.0;

/// The settings of a model that a copy takes from the model it was made of.
const OWN_SETTINGS: [&str; 6] = ["name", "colour", "visible", "parent", "offset", "plate"];

/// The settings of `object.copy`.
pub(super) fn copy_settings() -> Vec<ParamDef> {
    let count = setting(
        "count",
        "Count",
        ParamType::Int { min: 1, max: 1000 },
        Some(Value::Int(1)),
        "How many copies.",
    );
    vec![objects_setting(), count]
}

fn is_group(document: &Document, node: ObjectId) -> bool {
    document
        .object(node)
        .is_some_and(|object| is_kind(object, GROUP))
}

/// A vector setting of the own Place of `model`, zero when it has none.
fn own_value(document: &Document, model: ObjectId, setting: &str) -> DVec3 {
    let place = copies::own_place(document, model).and_then(|place| document.object(place));
    match place.and_then(|place| place.value(&name(setting))) {
        Some(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
        _ => DVec3::ZERO,
    }
}

/// Where `model` stands, seen from the first model of its set.
fn spot_of(document: &Document, model: ObjectId) -> CopySpot {
    let first = copies::set_of(document, model)[0];
    if first == model {
        return CopySpot {
            turn: 0.0,
            shift: DVec3::ZERO,
        };
    }
    let from = |setting| own_value(document, model, setting) - own_value(document, first, setting);
    CopySpot {
        turn: from("turn").z,
        shift: from("move"),
    }
}

/// Adds a copy of `model`, `shift` away from it, with its settings. Returns the new model.
fn copy_model(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    shift: DVec3,
) -> Result<ObjectId, CommandError> {
    let mut spot = spot_of(edit.document(), model);
    spot.shift += shift;
    let made = copies::add_copies(edit, model, &[spot])?[0];
    let values: Vec<_> = OWN_SETTINGS
        .iter()
        .filter_map(|setting| {
            let value = edit.document().object(model)?.value(&name(setting))?;
            Some((name(setting), value.clone()))
        })
        .collect();
    for (setting, value) in values {
        edit.set(made, &setting, value)?;
    }
    Ok(made)
}

/// Copies `group`, `shift` away from it, with its groups and models. Returns the new group.
fn copy_group(
    edit: &mut Transaction<'_>,
    group: ObjectId,
    shift: DVec3,
) -> Result<ObjectId, CommandError> {
    let object = edit.document().object(group);
    let mut values = object.map_or_else(ParamValues::new, |group| group.values().clone());
    let moved = match values.get(&name("move")) {
        Some(Value::Point3(moved)) => *moved,
        _ => DVec3::ZERO,
    };
    values.insert(name("move"), Value::Point3(moved + shift));
    values.insert(name("node"), Value::List(Vec::new()));
    let kind = KindId::parse(GROUP).expect("a built-in kind id is valid");
    let made = edit.insert(&kind, values)?;
    copy_members(edit, group, made)?;
    Ok(made)
}

/// Gives `to` a copy of everything that moves with `from`.
fn copy_members(
    edit: &mut Transaction<'_>,
    from: ObjectId,
    to: ObjectId,
) -> Result<(), CommandError> {
    for member in scene::members(edit.document(), Some(from)) {
        let made = if is_group(edit.document(), member) {
            copy_group(edit, member, DVec3::ZERO)?
        } else {
            let made = copy_model(edit, member, DVec3::ZERO)?;
            copy_members(edit, member, made)?;
            made
        };
        edit.set(made, &name("parent"), Value::Ref(Some(to)))?;
    }
    Ok(())
}

/// Puts `count` copies of each chosen node in a row to its right.
pub(super) fn copy(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let count = match params.get(&name("count")) {
        Some(&Value::Int(count)) => count,
        _ => 1,
    };
    let document = context.session().editor().document();
    let mut rows = Vec::new();
    for node in topmost(document, &nodes) {
        // A model is copied alone, a group with all it holds.
        let models = if is_group(document, node) {
            models_under(document, &[node])
        } else {
            vec![node]
        };
        let bounds = parts_of(context.shapes(), &models, |_| None)?
            .iter()
            .filter_map(|(mesh, placement)| placed_bounds(mesh, placement))
            .reduce(Box3::union);
        if let Some(bounds) = bounds {
            rows.push((node, bounds.size().x + GAP_MM));
        }
    }
    context.edit(|edit| {
        for (node, step) in rows {
            for index in 1..=count {
                let shift = DVec3::new(index as f64 * step, 0.0, 0.0);
                if is_group(edit.document(), node) {
                    copy_group(edit, node, shift)?;
                } else {
                    copy_model(edit, node, shift)?;
                }
            }
        }
        Ok(())
    })
}

/// Gives each chosen model its own steps.
pub(super) fn separate(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let models = models_under(context.session().editor().document(), &nodes);
    context.edit(|edit| {
        for model in models {
            if copies::set_of(edit.document(), model).len() > 1 {
                copies::separate(edit, model)?;
            }
        }
        Ok(())
    })
}
