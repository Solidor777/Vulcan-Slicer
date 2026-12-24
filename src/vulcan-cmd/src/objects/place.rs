// SPDX-License-Identifier: AGPL-3.0-only
//! Moving, turning and scaling: which Place step of a model is changed, and the settings that turn
//! several objects about one centre.

use std::collections::BTreeSet;

use glam::{DAffine3, DMat3, DVec3};
use vulcan_geom::Box3;
use vulcan_graph::eval::visible;
use vulcan_graph::frames::{turn_angles, turn_matrix, turn_of};
use vulcan_graph::scene::{self, GROUP, MODEL, PLACE};
use vulcan_graph::{Document, KindId, ObjectId, ParamDef, ParamType, ParamValues, Unit, Value};

use super::object::{BAD_CENTRE, UNEVEN_GROUP, refusal};
use super::{is_kind, name, setting};
use crate::{CommandContext, CommandError, Session, Shapes};

/// The settings of a Place step that hold its three factors.
pub(crate) const FACTORS: [&str; 3] = ["scale_x", "scale_y", "scale_z"];

/// The Place step a move, turn or scale of a model changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceTarget {
    /// This Place step.
    Edit(ObjectId),
    /// A new Place step after this one, or first.
    NewAfter(Option<ObjectId>),
}

/// The Place step of `model` to change: the shown step, else the selected step, if it is a Place;
/// otherwise a new one after the shown step; with none shown, the last step if it is a Place, else
/// a new one at the end. A Place that is off or frozen does not count, since changing it moves
/// nothing.
pub fn place_target(session: &Session, model: ObjectId) -> PlaceTarget {
    let document = session.editor().document();
    let steps = scene::steps_of(document, model);
    let is_place = |step: ObjectId| {
        document.object(step).is_some_and(|object| {
            is_kind(object, PLACE)
                && object.value(&name("on")) != Some(&Value::Bool(false))
                && object.value(&name("frozen")) != Some(&Value::Bool(true))
        })
    };
    let shown = session
        .shown()
        .get(&model)
        .copied()
        .filter(|step| steps.contains(step));
    let selected = session.selected_step().filter(|step| steps.contains(step));
    if let Some(step) = shown.or(selected).filter(|&step| is_place(step)) {
        return PlaceTarget::Edit(step);
    }
    match (shown, steps.last().copied()) {
        (Some(shown), _) => PlaceTarget::NewAfter(Some(shown)),
        (None, Some(last)) if is_place(last) => PlaceTarget::Edit(last),
        (None, last) => PlaceTarget::NewAfter(last),
    }
}

/// What a command does to the placement of its objects.
pub(super) enum Transform {
    Move(DVec3),
    Turn(DMat3, Option<DVec3>),
    Scale(DVec3, Option<DVec3>),
}

impl Transform {
    pub(super) fn moving(params: &ParamValues) -> Result<Transform, CommandError> {
        Ok(Transform::Move(vector(params, "by")))
    }

    pub(super) fn turning(params: &ParamValues) -> Result<Transform, CommandError> {
        let by = turn_matrix(vector(params, "by"));
        Ok(Transform::Turn(by, centre(params)?))
    }

    pub(super) fn scaling(params: &ParamValues) -> Result<Transform, CommandError> {
        let factors = DVec3::from_array(["x", "y", "z"].map(|axis| number(params, axis, 1.0)));
        Ok(Transform::Scale(factors, centre(params)?))
    }
}

/// The `by` setting of a move or a turn.
pub(super) fn by_setting(ty: ParamType, help: &str) -> ParamDef {
    setting("by", "By", ty, None, help)
}

/// The `centre` setting of a turn or a scale: no numbers, or a point.
pub(super) fn centre_setting() -> ParamDef {
    let item = ParamType::Number {
        unit: Unit::Millimetre,
        min: f64::MIN,
        max: f64::MAX,
    };
    let ty = ParamType::List {
        item: Box::new(item),
        min_len: 0,
        max_len: 3,
    };
    setting(
        "centre",
        "Centre",
        ty,
        Some(Value::List(Vec::new())),
        "The point that stays still; empty for the centre of the objects.",
    )
}

/// The three factor settings of a scale.
pub(super) fn factor_settings() -> [ParamDef; 3] {
    [("x", "X"), ("y", "Y"), ("z", "Z")].map(|(id, label)| {
        let ty = ParamType::Number {
            unit: Unit::Dimensionless,
            min: 0.0001,
            max: 10000.0,
        };
        setting(
            id,
            label,
            ty,
            Some(Value::number(1.0)),
            "Factor along the axis.",
        )
    })
}

fn centre(params: &ParamValues) -> Result<Option<DVec3>, CommandError> {
    let Some(Value::List(items)) = params.get(&name("centre")) else {
        return Ok(None);
    };
    let numbers: Vec<f64> = items
        .iter()
        .filter_map(|item| match item {
            Value::Number { value, .. } => Some(*value),
            _ => None,
        })
        .collect();
    match numbers[..] {
        [] => Ok(None),
        [x, y, z] => Ok(Some(DVec3::new(x, y, z))),
        _ => Err(refusal(BAD_CENTRE)),
    }
}

fn vector(values: &ParamValues, setting: &str) -> DVec3 {
    match values.get(&name(setting)) {
        Some(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
        _ => DVec3::ZERO,
    }
}

fn number(values: &ParamValues, setting: &str, default: f64) -> f64 {
    match values.get(&name(setting)) {
        Some(Value::Number { value, .. }) => *value,
        _ => default,
    }
}

/// The point that a turn or a scale of several `nodes` keeps still: the middle of the box around
/// the visible models that move with them, or around all of those models when every one is
/// hidden. `world_box` gives the box around a model, and `None` comes back when no model has one.
pub fn common_centre(
    document: &Document,
    nodes: &[ObjectId],
    mut world_box: impl FnMut(ObjectId) -> Option<Box3>,
) -> Option<DVec3> {
    let mut waiting = nodes.to_vec();
    let mut models = Vec::new();
    while let Some(node) = waiting.pop() {
        waiting.extend(scene::members(document, Some(node)));
        if document
            .object(node)
            .is_some_and(|object| is_kind(object, MODEL))
        {
            models.push(node);
        }
    }
    if models.iter().any(|&model| visible(document, model)) {
        models.retain(|&model| visible(document, model));
    }
    models
        .into_iter()
        .filter_map(&mut world_box)
        .reduce(Box3::union)
        .map(Box3::centre)
}

/// [`common_centre`] of the models as `shapes` holds them.
pub(super) fn centre_of(
    shapes: &dyn Shapes,
    document: &Document,
    nodes: &[ObjectId],
) -> Option<DVec3> {
    common_centre(document, nodes, |model| shapes.world_box(model))
}

/// Where the placement settings of one node are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Record {
    /// A group or an existing Place step.
    Existing(ObjectId),
    /// A new Place step.
    New {
        /// The model that gets the step.
        model: ObjectId,
        /// The step it follows, or `None` when it goes first.
        after: Option<ObjectId>,
    },
}

/// The placement of one node as it is before a move, turn or scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// Where the settings are written.
    pub record: Record,
    /// The pivot in its own coordinates.
    pub pivot: DVec3,
    /// The pivot in the plate, before the move.
    pub at: DVec3,
    /// The move setting, in millimetres.
    pub moved: DVec3,
    /// The turn about X, then Y, then Z, in radians.
    pub turn: DVec3,
    /// The factors: one for a group, three for a Place.
    pub scale: DVec3,
    /// Takes a point of the plate as these settings leave it to where it is drawn, which the
    /// steps between them and the shown one change.
    pub carried: DAffine3,
    /// The turn that those steps put on the axes of these settings: a turn by `t` here is seen
    /// as `seen * t * seen.transpose()`.
    pub seen: DMat3,
    /// The own axes of the shape as it is drawn, along which it scales.
    pub axes: DMat3,
}

/// A frame that the settings of a placement are given in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceFrame {
    /// The frame this group or model starts from.
    Start(ObjectId),
    /// The frame of this model's shape before this step.
    Before(ObjectId, ObjectId),
    /// The frame of this model's shape after its last step.
    End(ObjectId),
    /// The frame this group passes on to what is attached to it.
    Passed(ObjectId),
}

/// Whether `step` is on and frozen, so that no earlier step moves what comes after it.
fn holds_frame(document: &Document, step: ObjectId) -> bool {
    document.object(step).is_some_and(|object| {
        object.value(&name("on")) != Some(&Value::Bool(false))
            && object.value(&name("frozen")) == Some(&Value::Bool(true))
    })
}

/// How the settings of `record`, a Place step of `model`, are drawn: `carried`, `seen` and `axes`
/// of [`Placed`].
fn seen_through(
    session: &Session,
    model: ObjectId,
    record: Record,
    frame_of: impl Fn(PlaceFrame) -> DAffine3,
) -> (DAffine3, DMat3, DMat3) {
    let document = session.editor().document();
    let steps = scene::steps_of(document, model);
    // How many steps have run once `step`, or none, has.
    let run = |step: Option<ObjectId>| {
        step.and_then(|step| steps.iter().position(|&known| known == step))
            .map_or(0, |index| index + 1)
    };
    let frame = |run: usize| {
        frame_of(steps.get(run).map_or(PlaceFrame::End(model), |&next| {
            PlaceFrame::Before(model, next)
        }))
    };
    let edited = run(match record {
        Record::Existing(step) => Some(step),
        Record::New { after, .. } => after,
    });
    // The model is drawn as its shown step leaves it, else as its last one does.
    let shown = session
        .shown()
        .get(&model)
        .map_or(steps.len(), |&step| run(Some(step)));
    let (after, drawn) = (frame(edited), frame(shown));
    let held = steps
        .get(edited..shown)
        .is_some_and(|later| later.iter().any(|&step| holds_frame(document, step)));
    let seen = if held {
        DMat3::IDENTITY
    } else {
        turn_of(drawn.matrix3) * turn_of(after.matrix3).transpose()
    };
    (drawn * after.inverse(), seen, turn_of(drawn.matrix3))
}

/// What a move, turn or scale of `node`, a model or a group, starts from: the record it writes
/// and the settings there now. `frame_of` reads the frame the record works in.
pub fn placed(
    session: &Session,
    node: ObjectId,
    frame_of: impl Fn(PlaceFrame) -> DAffine3,
) -> Placed {
    let document = session.editor().document();
    let is_group = document
        .object(node)
        .is_some_and(|object| is_kind(object, GROUP));
    let (record, frame) = if is_group {
        (Record::Existing(node), PlaceFrame::Start(node))
    } else {
        match place_target(session, node) {
            PlaceTarget::Edit(step) => (Record::Existing(step), PlaceFrame::Before(node, step)),
            PlaceTarget::NewAfter(after) => {
                let steps = scene::steps_of(document, node);
                let next = after
                    .and_then(|after| steps.iter().position(|&step| step == after))
                    .map_or(0, |index| index + 1);
                let frame = match steps.get(next) {
                    Some(&next) => PlaceFrame::Before(node, next),
                    None => PlaceFrame::End(node),
                };
                (Record::New { model: node, after }, frame)
            }
        }
    };
    let values = match record {
        Record::Existing(id) => document.object(id).map(|object| object.values()),
        Record::New { .. } => None,
    };
    let (pivot, moved, turn, scale) = match values {
        Some(values) => {
            let scale = if is_group {
                DVec3::splat(number(values, "scale", 1.0))
            } else {
                DVec3::from_array(FACTORS.map(|factor| number(values, factor, 1.0)))
            };
            (
                vector(values, "pivot"),
                vector(values, "move"),
                vector(values, "turn"),
                scale,
            )
        }
        None => {
            // A new Place turns and scales about the middle of the imported mesh's box.
            let import = scene::steps_of(document, node).first().copied();
            let pivot = import
                .and_then(|step| document.object(step))
                .map_or(DVec3::ZERO, |step| vector(step.values(), "reference_point"));
            (pivot, DVec3::ZERO, DVec3::ZERO, DVec3::ONE)
        }
    };
    let at = frame_of(frame).transform_point3(pivot);
    // Nothing runs after the settings of a group.
    let (carried, seen, axes) = if is_group {
        let axes = turn_of(frame_of(PlaceFrame::Passed(node)).matrix3);
        (DAffine3::IDENTITY, DMat3::IDENTITY, axes)
    } else {
        seen_through(session, node, record, frame_of)
    };
    Placed {
        record,
        pivot,
        at,
        moved,
        turn,
        scale,
        carried,
        seen,
        axes,
    }
}

/// Moves, turns or scales `nodes`, none of which moves with another of them.
pub(super) fn transform(
    context: &mut CommandContext<'_>,
    nodes: &[ObjectId],
    how: &Transform,
) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let groups: BTreeSet<ObjectId> = nodes
        .iter()
        .copied()
        .filter(|&node| {
            document
                .object(node)
                .is_some_and(|object| is_kind(object, GROUP))
        })
        .collect();
    if let Transform::Scale(factors, _) = how
        && !groups.is_empty()
        && (factors.x != factors.y || factors.y != factors.z)
    {
        return Err(refusal(UNEVEN_GROUP));
    }
    let placed: Vec<(bool, Placed)> = nodes
        .iter()
        .map(|&node| {
            let shapes = context.shapes();
            let now = placed(context.session(), node, |frame| match frame {
                PlaceFrame::Start(node) => shapes.start_frame(node),
                PlaceFrame::Before(model, step) => shapes.frame_before(model, step),
                PlaceFrame::End(model) => shapes.end_frame(model),
                PlaceFrame::Passed(node) => shapes.passed_frame(node),
            });
            (groups.contains(&node), now)
        })
        .collect();
    // A turn or scale that names no centre takes one object about its own pivot and several about
    // the middle of the box around them, which only then is worked out.
    let common = match how {
        Transform::Turn(_, None) | Transform::Scale(_, None) if placed.len() > 1 => {
            centre_of(context.shapes(), document, nodes)
        }
        _ => None,
    };
    let shown: Vec<bool> = nodes
        .iter()
        .map(|node| context.session().shown().contains_key(node))
        .collect();
    let mut done = BTreeSet::new();
    let made = context.edit(|edit| {
        let mut made = Vec::new();
        for ((is_group, mut now), shown) in placed.into_iter().zip(shown) {
            let pivot_now = now.at + now.moved;
            match *how {
                Transform::Move(by) => now.moved += by,
                // The turn and its centre are those of the model as it is drawn, which later
                // steps have turned and moved.
                Transform::Turn(by, centre) => {
                    let drawn = now.carried.transform_point3(pivot_now);
                    let centre = centre.or(common).unwrap_or(drawn);
                    let own = now.seen.transpose() * by * now.seen;
                    now.turn = turn_angles(own * turn_matrix(now.turn), now.turn);
                    now.moved += centre + by * (drawn - centre) - drawn;
                }
                Transform::Scale(factors, centre) => {
                    let centre = centre.or(common).unwrap_or(pivot_now);
                    now.scale *= factors;
                    now.moved = centre + factors * (pivot_now - centre) - now.at;
                }
            }
            let mut values = ParamValues::from([
                (name("move"), Value::Point3(now.moved)),
                (name("turn"), Value::Rotation(now.turn)),
            ]);
            if is_group {
                values.insert(name("scale"), Value::number(now.scale.x));
            } else {
                for (factor, value) in FACTORS.iter().zip(now.scale.to_array()) {
                    values.insert(name(factor), Value::number(value));
                }
            }
            match now.record {
                Record::Existing(id) => {
                    // A step two models share changes once.
                    if done.insert(id) {
                        for (setting, value) in values {
                            edit.set(id, &setting, value)?;
                        }
                    }
                }
                Record::New { model, after } => {
                    values.insert(name("pivot"), Value::Point3(now.pivot));
                    let kind = KindId::parse(PLACE).expect("a built-in kind id is valid");
                    let step = edit.insert(&kind, values)?;
                    scene::insert_step(edit, model, step, after)?;
                    // A model that shows a step goes on to show the new one, so the result of
                    // the command is seen and the next run changes the same step.
                    if shown {
                        made.push((model, step));
                    }
                }
            }
        }
        Ok(made)
    })?;
    for (model, step) in made {
        context.show_step(model, Some(step));
    }
    Ok(())
}
