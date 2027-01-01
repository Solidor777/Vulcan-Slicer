// SPDX-License-Identifier: AGPL-3.0-only
//! Filling the plate with copies of a model or group, as a job.

use std::f64::consts::FRAC_PI_2;

use glam::{DMat3, DVec3};
use vulcan_geom::arrange::{ArrangeSettings, Footprint, fill};
use vulcan_graph::copies;
use vulcan_graph::frames::{turn_angles, turn_matrix, turn_of};
use vulcan_graph::scene::GROUP;
use vulcan_graph::{
    Message, ObjectId, ParamType, ParamValues, QualifiedName, Transaction, Unit, Value,
};
use vulcan_task::Queue;

use super::arrange::{bed, piece, pieces, standing};
use super::copy::{duplicate, plan_at};
use super::object::{NOTHING, reference, refusal};
use super::place::placed_now;
use super::{command_id, given_ref, is_kind, link, name, schema, setting};
use crate::{CommandContext, CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork};

pub(super) const CHANGED: &str = "object.fill_changed";
pub(super) const FULL: &str = "object.plate_full";
pub(super) const ADDED_ONE: &str = "object.copy_added";
pub(super) const ADDED: &str = "object.copies_added";

/// The most copies one run adds, and how many it adds at most unless told.
const MOST: i64 = 1000;
const USUAL_MOST: i64 = 500;

fn start(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let document = start.session.editor().document();
    let object = given_ref(params, "object")
        .or_else(|| start.session.selection().primary())
        .ok_or_else(|| refusal(NOTHING))?;
    let mut top = object;
    while let Some(parent) = link(document, top, "parent") {
        top = parent;
    }
    let (plate, plate_mm) = bed(document, link(document, top, "plate"))?;
    let outline = piece(start, &start.shapes.tools(), object, &[])?;
    if outline.is_empty() {
        return Err(refusal(NOTHING));
    }
    let outlines: Vec<_> = pieces(start, plate, &[])?
        .into_iter()
        .map(|(_, parts)| parts)
        .collect();
    let started = standing(document, start.shapes);
    let mut settings = ArrangeSettings::default();
    if let Some(&Value::Number { value, .. }) = params.get(&name("gap")) {
        settings.gap_mm = value;
    }
    if let Some(&Value::Bool(turns)) = params.get(&name("turn")) {
        settings.turns = turns;
    }
    let most = match params.get(&name("most")) {
        Some(&Value::Int(most)) => most,
        _ => USUAL_MOST,
    };
    let most = usize::try_from(most).unwrap_or_default();
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            // A cancelled job's error is dropped with it.
            let stopped = |_| refusal(NOTHING);
            let taken = outlines
                .iter()
                .map(|parts| Footprint::of(parts, task))
                .collect::<Result<Vec<_>, _>>()
                .map_err(stopped)?;
            let item = Footprint::of(&outline, task).map_err(stopped)?;
            let places = fill(&taken, &item, plate_mm, &settings, most, task).map_err(stopped)?;
            let finish: JobFinish = Box::new(move |context| {
                let document = context.session().editor().document();
                if standing(document, context.shapes()) != started {
                    return Err(refusal(CHANGED));
                }
                // A copy turns about the pivot of the piece, the places about its middle.
                let placed = placed_now(context, object);
                let pivot = placed.carried.transform_point3(placed.at + placed.moved);
                let (shifts, turns): (Vec<DVec3>, Vec<f64>) = places
                    .iter()
                    .map(|place| {
                        let turn = f64::from(place.quarter_turns) * FRAC_PI_2;
                        let about = place.about.extend(pivot.z);
                        let swung = about + DMat3::from_rotation_z(turn) * (pivot - about);
                        (place.shift.extend(0.0) + swung - pivot, turn)
                    })
                    .unzip();
                add(context, object, shifts, &turns)
            });
            Ok(finish)
        }),
    })
}

/// Adds a linked copy of `object` at each of `shifts`, turned about the vertical by the entry of
/// `turns`, and says how many.
fn add(
    context: &mut CommandContext<'_>,
    object: ObjectId,
    shifts: Vec<DVec3>,
    turns: &[f64],
) -> Result<(), CommandError> {
    let count = shifts.len();
    if count > 0 {
        let plan = plan_at(context, object, shifts);
        // The vertical of the plate in the coordinates the copies' settings are in.
        let parent = turn_of(context.shapes().start_frame(object).matrix3);
        let vertical = parent.transpose() * DVec3::Z;
        context.edit(|edit| {
            for (made, &turn) in duplicate(edit, &plan)?.into_iter().zip(turns) {
                if turn != 0.0 {
                    turn_copy(edit, made, vertical, turn)?;
                }
            }
            Ok(())
        })?;
    }
    let key = match count {
        0 => FULL,
        1 => ADDED_ONE,
        _ => ADDED,
    };
    let key = QualifiedName::parse(key).expect("a built-in message key is valid");
    let count = Value::Int(i64::try_from(count).unwrap_or(MOST));
    context.say(Message::new(key).with_arg(name("count"), count));
    Ok(())
}

/// Turns the copy `made` by `turn` more about the vertical of the plate, `vertical` in the
/// coordinates of its settings: a group by its own settings, a model by its own Place.
fn turn_copy(
    edit: &mut Transaction<'_>,
    made: ObjectId,
    vertical: DVec3,
    turn: f64,
) -> Result<(), CommandError> {
    let document = edit.document();
    let is_group = document
        .object(made)
        .is_some_and(|object| is_kind(object, GROUP));
    let record = if is_group {
        Some(made)
    } else {
        copies::own_place(document, made)
    };
    let Some(record) = record else {
        return Ok(());
    };
    let turned = match document
        .object(record)
        .and_then(|object| object.value(&name("turn")))
    {
        Some(Value::Rotation(turned)) => *turned,
        _ => DVec3::ZERO,
    };
    let by = DMat3::from_axis_angle(vertical, turn) * turn_matrix(turned);
    let to = turn_angles(by, turned + DVec3::Z * turn);
    edit.set(record, &name("turn"), Value::Rotation(to))?;
    Ok(())
}

/// The command `plate.fill`.
pub(crate) fn fill_command() -> CommandDef {
    let gap = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.0,
        max: 100.0,
    };
    let settings = vec![
        reference("object", "Object", "Empty for what was selected last."),
        setting(
            "gap",
            "Distance",
            gap,
            Some(Value::mm(ArrangeSettings::default().gap_mm)),
            "The room left between one model and the next.",
        ),
        setting(
            "turn",
            "Rotate models",
            ParamType::Bool,
            Some(Value::Bool(true)),
            "Lets models turn a quarter circle to fit closer together.",
        ),
        setting(
            "most",
            "At most",
            ParamType::Int { min: 1, max: MOST },
            Some(Value::Int(USUAL_MOST)),
            "The most copies to add.",
        ),
    ];
    CommandDef::job(command_id("plate.fill"), "Fill plate", start).with_params(schema(settings))
}
