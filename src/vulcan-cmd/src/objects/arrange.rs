// SPDX-License-Identifier: AGPL-3.0-only
//! Arranging the models of a plate, as a job.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use glam::{DAffine3, DMat3, DVec2, DVec3};
use vulcan_geom::Mesh;
use vulcan_geom::arrange::{ArrangeSettings, Footprint, arrange};
use vulcan_graph::eval::{ShapeKey, visible};
use vulcan_graph::scene::{self, MODEL, PLATE};
use vulcan_graph::{Document, KindId, ObjectId, ParamType, ParamValues, Unit, Value};
use vulcan_task::Queue;

use super::object::{NOTHING, reference, refusal};
use super::place::{self, Motion, Transform, models_under};
use super::{command_id, given_ref, link, name, parts_of, schema, setting};
use crate::slice::NO_MACHINE;
use crate::{CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, KeyChord, Shapes};

pub(super) const CHANGED: &str = "object.arrange_changed";

/// Every body of a piece, with its placement on the plate.
pub(super) type Parts = Vec<(Arc<Mesh>, DAffine3)>;

/// What arranging depends on of one model: its shape and where it stands.
pub(super) type Standing = (ObjectId, Option<ShapeKey>, DAffine3);

pub(super) fn standing(document: &Document, shapes: &dyn Shapes) -> Vec<Standing> {
    let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    document
        .objects_of_kind(&kind)
        .map(|model| {
            let id = model.id();
            (id, shapes.shape_key(id), shapes.end_frame(id))
        })
        .collect()
}

/// The plate `given`, or else the first one, with its width and depth. Refuses a plate without a
/// printer, whose size is not a build volume.
pub(super) fn bed(
    document: &Document,
    given: Option<ObjectId>,
) -> Result<(ObjectId, DVec2), CommandError> {
    let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
    let plate = given
        .and_then(|id| document.object(id))
        .or_else(|| document.objects_of_kind(&kind).next())
        .ok_or_else(|| refusal(NOTHING))?;
    let Some(&Value::Point3(size)) = plate.value(&name("size")) else {
        return Err(refusal(NOTHING));
    };
    if crate::plate::machine(document, plate.id()).is_none() {
        return Err(refusal(NO_MACHINE));
    }
    Ok((plate.id(), size.truncate()))
}

/// The bodies that take room where `node` stands, without those of the models `without`. A group,
/// and a model with what is attached to it, is one piece.
pub(super) fn piece(
    start: &JobStart<'_>,
    tools: &BTreeSet<ObjectId>,
    node: ObjectId,
    without: &[ObjectId],
) -> Result<Parts, CommandError> {
    let document = start.session.editor().document();
    let mut models = models_under(document, &[node]);
    // A slice leaves hidden models and tools out, so they take no room.
    models.retain(|&model| {
        visible(document, model) && !tools.contains(&model) && !without.contains(&model)
    });
    parts_of(start.shapes, &models, |_| None)
}

/// The pieces that stand on `plate`, each node with its bodies, without the models `without`.
pub(super) fn pieces(
    start: &JobStart<'_>,
    plate: ObjectId,
    without: &[ObjectId],
) -> Result<Vec<(ObjectId, Parts)>, CommandError> {
    let document = start.session.editor().document();
    let tools = start.shapes.tools();
    let mut pieces = Vec::new();
    for node in scene::members(document, None) {
        if link(document, node, "plate") != Some(plate) {
            continue;
        }
        let parts = piece(start, &tools, node, without)?;
        if !parts.is_empty() {
            pieces.push((node, parts));
        }
    }
    Ok(pieces)
}

fn start(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let document = start.session.editor().document();
    let (plate, plate_mm) = bed(document, given_ref(params, "plate"))?;
    let (nodes, outlines): (Vec<ObjectId>, Vec<Parts>) =
        pieces(start, plate, &[])?.into_iter().unzip();
    let started = standing(document, start.shapes);
    let mut settings = ArrangeSettings::default();
    if let Some(&Value::Number { value, .. }) = params.get(&name("gap")) {
        settings.gap_mm = value;
    }
    if let Some(&Value::Bool(turns)) = params.get(&name("turns")) {
        settings.turns = turns;
    }
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            // A cancelled job's error is dropped with it.
            let stopped = |_| refusal(NOTHING);
            let items = outlines
                .iter()
                .map(|parts| Footprint::of(parts, task))
                .collect::<Result<Vec<_>, _>>()
                .map_err(stopped)?;
            let motions: BTreeMap<ObjectId, Motion> = arrange(&items, plate_mm, &settings, task)
                .map_err(stopped)?
                .into_iter()
                .map(|moved| {
                    let angle = f64::from(moved.quarter_turns) * FRAC_PI_2;
                    let motion = Motion {
                        turn: DMat3::from_rotation_z(angle),
                        centre: Some(moved.about.extend(0.0)),
                        shift: DVec3::new(moved.shift.x, moved.shift.y, 0.0),
                    };
                    (nodes[moved.index], motion)
                })
                .collect();
            let finish: JobFinish = Box::new(move |context| {
                let document = context.session().editor().document();
                if standing(document, context.shapes()) != started {
                    return Err(refusal(CHANGED));
                }
                place::transform(context, &nodes, &[], &Transform::Each(motions))
            });
            Ok(finish)
        }),
    })
}

/// The command `plate.arrange`.
pub(crate) fn arrange_command() -> CommandDef {
    let gap = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.0,
        max: 100.0,
    };
    let settings = vec![
        reference("plate", "Plate", "Empty for the first plate."),
        setting(
            "gap",
            "Distance",
            gap,
            Some(Value::mm(ArrangeSettings::default().gap_mm)),
            "The room left between one model and the next.",
        ),
        setting(
            "turns",
            "Rotate models",
            ParamType::Bool,
            Some(Value::Bool(true)),
            "Lets models turn a quarter circle to fit closer together.",
        ),
    ];
    CommandDef::job(command_id("plate.arrange"), "Arrange", start)
        .with_params(schema(settings))
        .with_shortcut(KeyChord::parse("A").expect("a built-in shortcut is valid"))
}
