// SPDX-License-Identifier: AGPL-3.0-only
//! Copies of a model: a set of models that share their steps, each but for its own Place.
//!
//! Every copy names the first model of its set in `copy_of`. The steps of the models of a set are
//! the same up to the last one, a Place that holds where that model stands: its position and its
//! turn about the vertical. A model with a Supports step has such a Place of its own also without
//! copies, so that its supports are not made again when it moves or turns on the plate.

use std::collections::BTreeMap;

use glam::DVec3;

use crate::frames::vector;
use crate::scene::{
    MODEL, PLACE, SUPPORTS, copy_step, insert_step, kind, param, stands_on_supports, steps_of,
    target,
};
use crate::{Document, EditError, ObjectId, ParamValues, Transaction, Value};

#[cfg(test)]
mod tests;

/// Where a copy stands, seen from the first model of its set: a turn about the vertical through
/// that model's pivot, then a shift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CopySpot {
    /// The turn, in radians.
    pub turn: f64,
    /// The shift, in millimetres.
    pub shift: DVec3,
}

/// The models of the set of `model`: the first model, then its copies, oldest first. Only the model
/// itself when it has none.
pub fn set_of(document: &Document, model: ObjectId) -> Vec<ObjectId> {
    let name = param("copy_of");
    let first = target(document, model, &name).unwrap_or(model);
    let mut set: Vec<ObjectId> = document
        .objects_of_kind(&kind(MODEL))
        .map(|object| object.id())
        .filter(|&id| target(document, id, &name) == Some(first))
        .collect();
    if set.is_empty() {
        return vec![model];
    }
    set.insert(0, first);
    set
}

fn is_kind_of(document: &Document, step: ObjectId, id: &str) -> bool {
    document
        .object(step)
        .is_some_and(|object| *object.kind() == kind(id))
}

fn is_place(document: &Document, step: ObjectId) -> bool {
    is_kind_of(document, step, PLACE)
}

/// The Place that only `model` has, the last of its steps, when the model has copies or the Place
/// comes after a step that stands the model on supports.
pub fn own_place(document: &Document, model: ObjectId) -> Option<ObjectId> {
    let set = set_of(document, model);
    let chain = steps_of(document, model);
    let (&last, before) = chain.split_last()?;
    if set.len() < 2
        && !before
            .iter()
            .any(|&step| stands_on_supports(document, step))
    {
        return None;
    }
    let shared = set
        .iter()
        .any(|&other| other != model && steps_of(document, other).contains(&last));
    (is_place(document, last) && !shared).then_some(last)
}

/// The last Place that `model` shares with its copies, when it has copies and there is one. For a
/// model that stands on supports, the last Place before the first step that makes them, with or
/// without copies.
pub fn shared_place(document: &Document, model: ObjectId) -> Option<ObjectId> {
    let chain = steps_of(document, model);
    if let Some(first) = chain
        .iter()
        .position(|&step| stands_on_supports(document, step))
    {
        return chain[..first]
            .iter()
            .copied()
            .rfind(|&step| is_place(document, step));
    }
    if set_of(document, model).len() < 2 {
        return None;
    }
    let own = own_place(document, model);
    chain
        .into_iter()
        .rfind(|&step| Some(step) != own && is_place(document, step))
}

/// Gives `model` its own copy of each of `steps`, a run of its steps, that `shared` names, and
/// links the model's chain through the copies.
fn unshare(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    steps: &[ObjectId],
    shared: impl Fn(ObjectId) -> bool,
) -> Result<(), EditError> {
    let input = param("input");
    let mut copies = BTreeMap::new();
    for &step in steps {
        if shared(step) {
            let copy = copy_step(edit, step, &copies)?;
            copies.insert(step, copy);
        } else if let Some(&copy) =
            target(edit.document(), step, &input).and_then(|before| copies.get(&before))
        {
            edit.set(step, &input, Value::Ref(Some(copy)))?;
        }
    }
    let last = param("last");
    if let Some(&copy) = target(edit.document(), model, &last).and_then(|at| copies.get(&at)) {
        edit.set(model, &last, Value::Ref(Some(copy)))?;
    }
    Ok(())
}

/// Puts a new Place with the settings `values` at the end of the steps of `model`.
fn append_place(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    mut values: ParamValues,
) -> Result<(), EditError> {
    let last = param("last");
    let before = target(edit.document(), model, &last);
    values.insert(param("input"), Value::Ref(before));
    let place = edit.insert(&kind(PLACE), values)?;
    edit.set(model, &last, Value::Ref(Some(place)))
}

/// The settings of an own Place that changes nothing. Its pivot is the reference point of the
/// model's first step, the middle of the imported mesh.
pub(crate) fn still_place(document: &Document, model: ObjectId) -> ParamValues {
    steps_of(document, model)
        .first()
        .and_then(|&import| document.object(import))
        .and_then(|import| import.value(&param("reference_point")))
        .map(|centre| (param("pivot"), centre.clone()))
        .into_iter()
        .collect()
}

/// Splits the last Place of `model`, which has no copies, into one that keeps the tilt, the scales
/// and the height and an own Place with the position and the turn about the vertical. The model
/// stays where it is: the turns are applied about X, then Y, then Z, so the turn about Z comes
/// apart from the others. A Place that is off is not split, as its settings do not move the model,
/// nor is one up to the last frozen step, as that step keeps the frame it was frozen with.
fn split(edit: &mut Transaction<'_>, model: ObjectId) -> Result<(), EditError> {
    let document = edit.document();
    let chain = steps_of(document, model);
    let is = |step: ObjectId, name: &str, value: bool| {
        document
            .object(step)
            .is_some_and(|object| object.value(&param(name)) == Some(&Value::Bool(value)))
    };
    let held = chain.iter().rposition(|&step| is(step, "frozen", true));
    let found = chain
        .iter()
        .rposition(|&step| is_place(document, step) && !is(step, "on", false));
    let Some(at) = found.filter(|&at| held.is_none_or(|held| at > held)) else {
        let values = still_place(document, model);
        return append_place(edit, model, values);
    };
    // A Place that a model outside the set also has is not this model's to change.
    let others: Vec<Vec<ObjectId>> = document
        .objects_of_kind(&kind(MODEL))
        .filter(|other| other.id() != model)
        .map(|other| steps_of(document, other.id()))
        .collect();
    unshare(edit, model, &chain[at..], |step| {
        others.iter().any(|chain| chain.contains(&step))
    })?;
    let place = steps_of(edit.document(), model)[at];
    let object = edit.document().object(place);
    let values = object.ok_or(EditError::UnknownObject(place))?.values();
    let (turn, shift) = (vector(values, "turn"), vector(values, "move"));
    let mut own = ParamValues::from([
        (param("turn"), Value::Rotation(DVec3::new(0.0, 0.0, turn.z))),
        (
            param("move"),
            Value::Point3(DVec3::new(shift.x, shift.y, 0.0)),
        ),
    ]);
    if let Some(pivot) = values.get(&param("pivot")) {
        own.insert(param("pivot"), pivot.clone());
    }
    let tilt = Value::Rotation(DVec3::new(turn.x, turn.y, 0.0));
    edit.set(place, &param("turn"), tilt)?;
    let height = Value::Point3(DVec3::new(0.0, 0.0, shift.z));
    edit.set(place, &param("move"), height)?;
    append_place(edit, model, own)
}

/// Adds a Supports step with `settings` to `model`, just before its own Place, and returns it. A
/// model without an own Place first gets one; copies share the step.
pub fn add_supports(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    settings: ParamValues,
) -> Result<ObjectId, EditError> {
    let set = set_of(edit.document(), model);
    if set.len() < 2 {
        if own_place(edit.document(), model).is_none() {
            split(edit, model)?;
        }
    } else {
        // The step goes before the own Place of every copy, so each needs one.
        for member in set {
            if own_place(edit.document(), member).is_none() {
                let values = still_place(edit.document(), member);
                append_place(edit, member, values)?;
            }
        }
    }
    let before = steps_of(edit.document(), model)
        .iter()
        .rev()
        .nth(1)
        .copied();
    let step = edit.insert(&kind(SUPPORTS), settings)?;
    insert_step(edit, model, step, before)?;
    Ok(step)
}

/// Adds a copy of `model` at each of `spots` and returns the new models. A model without copies
/// first gets its own Place.
pub fn add_copies(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    spots: &[CopySpot],
) -> Result<Vec<ObjectId>, EditError> {
    let set = set_of(edit.document(), model);
    let first = set[0];
    if own_place(edit.document(), first).is_none() {
        if set.len() < 2 {
            split(edit, first)?;
        } else {
            let values = still_place(edit.document(), first);
            append_place(edit, first, values)?;
        }
    }
    let document = edit.document();
    let last = steps_of(document, first).last().copied();
    let place = last
        .and_then(|step| document.object(step))
        .ok_or(EditError::UnknownObject(first))?
        .values()
        .clone();
    let object = document.object(first);
    let original = object
        .ok_or(EditError::UnknownObject(first))?
        .values()
        .clone();
    let mut made = Vec::with_capacity(spots.len());
    for spot in spots {
        let mut own = place.clone();
        let turn = vector(&place, "turn") + DVec3::new(0.0, 0.0, spot.turn);
        own.insert(param("turn"), Value::Rotation(turn));
        let shift = vector(&place, "move") + spot.shift;
        own.insert(param("move"), Value::Point3(shift));
        own.insert(param("node"), Value::List(Vec::new()));
        own.insert(param("fold"), Value::Ref(None));
        own.insert(param("frozen"), Value::Bool(false));
        let step = edit.insert(&kind(PLACE), own)?;
        let mut copy = original.clone();
        copy.insert(param("last"), Value::Ref(Some(step)));
        copy.insert(param("copy_of"), Value::Ref(Some(first)));
        copy.insert(param("node"), Value::List(Vec::new()));
        made.push(edit.insert(&kind(MODEL), copy)?);
    }
    Ok(made)
}

/// Takes `model` out of its set and gives it its own copy of each step it shares with the others.
pub fn separate(edit: &mut Transaction<'_>, model: ObjectId) -> Result<(), EditError> {
    let document = edit.document();
    let set = set_of(document, model);
    let others: Vec<Vec<ObjectId>> = set
        .iter()
        .filter(|&&other| other != model)
        .map(|&other| steps_of(document, other))
        .collect();
    let chain = steps_of(document, model);
    if set[0] == model {
        hand_over(edit, model)?;
    }
    unshare(edit, model, &chain, |step| {
        others.iter().any(|chain| chain.contains(&step))
    })?;
    edit.set(model, &param("copy_of"), Value::Ref(None))
}

/// Makes the oldest copy of `first` the first model of its set. Call it before `first` is removed.
pub fn hand_over(edit: &mut Transaction<'_>, first: ObjectId) -> Result<(), EditError> {
    let set = set_of(edit.document(), first);
    let [_, next, rest @ ..] = set.as_slice() else {
        return Ok(());
    };
    let name = param("copy_of");
    edit.set(*next, &name, Value::Ref(None))?;
    for &copy in rest {
        edit.set(copy, &name, Value::Ref(Some(*next)))?;
    }
    Ok(())
}
