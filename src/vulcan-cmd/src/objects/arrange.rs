// SPDX-License-Identifier: AGPL-3.0-only
//! Arranging the models of a plate, as a job.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use glam::{DAffine3, DMat3, DVec2, DVec3};
use vulcan_geom::arrange::{ArrangeSettings, Footprint, arrange};
use vulcan_graph::eval::{ShapeKey, visible};
use vulcan_graph::scene::{self, MODEL, PLATE};
use vulcan_graph::{Document, KindId, ObjectId, ParamType, ParamValues, Unit, Value};
use vulcan_task::Queue;

use super::object::{NOTHING, reference, refusal};
use super::place::{self, Motion, Transform, models_under};
use super::{command_id, followers, given_ref, link, name, parts_of, root, schema, setting};
use crate::{CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, KeyChord, Shapes};

pub(super) const CHANGED: &str = "object.arrange_changed";

/// What arranging depends on of one model: its shape and where it stands.
type Standing = (ObjectId, Option<ShapeKey>, DAffine3);

fn standing(document: &Document, shapes: &dyn Shapes) -> Vec<Standing> {
    let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    document
        .objects_of_kind(&kind)
        .map(|model| {
            let id = model.id();
            (id, shapes.shape_key(id), shapes.end_frame(id))
        })
        .collect()
}

fn start(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let document = start.session.editor().document();
    let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
    let plate = given_ref(params, "plate")
        .and_then(|id| document.object(id))
        .or_else(|| document.objects_of_kind(&kind).next())
        .ok_or_else(|| refusal(NOTHING))?;
    let Some(&Value::Point3(size)) = plate.value(&name("size")) else {
        return Err(refusal(NOTHING));
    };
    let tools = start.shapes.tools();
    // Each tool moves with the piece its user is in.
    let followers: Vec<_> = followers(document, &tools)
        .into_iter()
        .filter(|&(node, _)| link(document, node, "parent").is_none())
        .map(|(node, user)| (node, root(document, user)))
        .collect();
    let mut nodes = Vec::new();
    let mut outlines = Vec::new();
    for node in scene::members(document, None) {
        if link(document, node, "plate") != Some(plate.id()) {
            continue;
        }
        // A group, and a model with what is attached to it, is one piece.
        let mut models = models_under(document, &[node]);
        // A slice leaves hidden models and tools out, so they take no room.
        models.retain(|&model| visible(document, model) && !tools.contains(&model));
        let parts = parts_of(start.shapes, &models, |_| None)?;
        if !parts.is_empty() {
            nodes.push(node);
            outlines.push(parts);
        }
    }
    let started = standing(document, start.shapes);
    let mut settings = ArrangeSettings::default();
    if let Some(&Value::Number { value, .. }) = params.get(&name("gap")) {
        settings.gap_mm = value;
    }
    if let Some(&Value::Bool(turns)) = params.get(&name("turns")) {
        settings.turns = turns;
    }
    let plate_mm = DVec2::new(size.x, size.y);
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
            let mut motions: BTreeMap<ObjectId, Motion> =
                arrange(&items, plate_mm, &settings, task)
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
            let mut nodes = nodes;
            for (node, user) in followers {
                if let Some(&motion) = motions.get(&user) {
                    motions.insert(node, motion);
                    nodes.push(node);
                }
            }
            let finish: JobFinish = Box::new(move |context| {
                let document = context.session().editor().document();
                if standing(document, context.shapes()) != started {
                    return Err(refusal(CHANGED));
                }
                place::transform(context, &nodes, &Transform::Each(motions))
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
            "Turn models",
            ParamType::Bool,
            Some(Value::Bool(true)),
            "Allow quarter turns about the vertical.",
        ),
    ];
    CommandDef::job(command_id("plate.arrange"), "Arrange", start)
        .with_params(schema(settings))
        .with_shortcut(KeyChord::parse("A").expect("a built-in shortcut is valid"))
}
