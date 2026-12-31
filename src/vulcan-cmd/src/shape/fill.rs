// SPDX-License-Identifier: AGPL-3.0-only
//! Making a hollow solid: a place of a Fill hollow step, on the wall below a point in the hollow,
//! or on the one above it in a recess of the underside, which has no wall below.

use std::sync::Arc;

use glam::DVec3;
use vulcan_geom::surface::SurfaceCache;
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{FILL, shape_end};
use vulcan_graph::{ObjectId, ParamType, ParamValues, QualifiedName, Unit, Value};
use vulcan_task::Queue;

use super::holes::step_after_hollow;
use super::vent::{Walls, number, point};
use super::{chosen_model, items_of, kind_id, model_setting, new_item, refusal};
use crate::command::{command_id, schema, setting};
use crate::steps::add_step;
use crate::{
    CommandContext, CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, MessageDef,
    Registrar, RegistryError,
};

#[cfg(test)]
mod tests;

const NO_WALL: &str = "shape.nothing_below";

/// Adds a fill with the settings `params` to the last Fill hollow step before the supports that is
/// on, not frozen and after every step that hollows the model. Where there is none, one is added
/// at the end of the shape.
fn push_fill(
    context: &mut CommandContext<'_>,
    model: ObjectId,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let step = step_after_hollow(document, model, FILL);
    let end = shape_end(document, model);
    let mut items = step.map_or_else(Vec::new, |step| items_of(document, step, "fills"));
    let fill = new_item(context, FILL, "fills", "fill", params, &items)?;
    items.push(fill);
    let fills = Value::Items(items);
    match step {
        Some(step) => context.edit(|edit| Ok(edit.set(step, &name("fills"), fills)?)),
        None => {
            let values = ParamValues::from([(name("fills"), fills)]);
            add_step(context, model, &kind_id(FILL), values, end, |_, _| Ok(()))
        }
    }
}

/// The job that looks for a wall of the hollow round the point and adds the fill there.
fn start(
    start: &JobStart<'_>,
    params: &ParamValues,
    surfaces: &Arc<SurfaceCache>,
) -> Result<JobWork, CommandError> {
    let model = chosen_model(start.session, params)?;
    let bodies = start
        .shapes
        .bodies(model, None)
        .map_err(CommandError::Failed)?;
    let at = point(params);
    let asked_height = number(params, "height");
    let surfaces = Arc::clone(surfaces);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            vulcan_prof::scope!(crate::CMD, "shape.fill_hollow");
            // A cancelled job's error is dropped with it.
            let walls = Walls::of(&bodies, &surfaces, task).map_err(|_| refusal(NO_WALL))?;
            // The step counts from the wall below; a recess of the underside is filled whole.
            let (wall, height) = match walls.entry(at, DVec3::NEG_Z) {
                Some(floor) if asked_height > 0.0 => (floor, asked_height + at.z - floor.at.z),
                Some(floor) => (floor, 0.0),
                None => {
                    let ceiling = walls.entry(at, DVec3::Z);
                    (ceiling.ok_or_else(|| refusal(NO_WALL))?, 0.0)
                }
            };
            let spot = walls.spot(wall);
            let spot = Value::Spot {
                at: spot.at,
                facing: spot.facing,
                origin: spot.origin,
            };
            let fill =
                ParamValues::from([(name("spot"), spot), (name("height"), Value::mm(height))]);
            let finish: JobFinish = Box::new(move |context| push_fill(context, model, &fill));
            Ok(finish)
        }),
    })
}

/// Registers the command `shape.fill_hollow`.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let key = QualifiedName::parse(NO_WALL).expect("a built-in message key is valid");
    registrar.message(MessageDef::new(
        key,
        "No wall of a hollow lies above or below this place.",
    ))?;
    let height = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.0,
        max: 1000.0,
    };
    let settings = vec![
        model_setting(),
        setting(
            "at",
            "Place",
            ParamType::Point3,
            None,
            "A point inside the hollow.",
        ),
        setting(
            "height",
            "Height",
            height,
            Some(Value::mm(0.0)),
            "How far above the place the hollow is filled. 0 fills a shut hollow, or a recess in \
             the underside, whole.",
        ),
    ];
    let surfaces: Arc<SurfaceCache> = Arc::default();
    let command = CommandDef::job(
        command_id("shape.fill_hollow"),
        "Fill hollow",
        move |job, params| start(job, params, &surfaces),
    );
    registrar.command(command.with_params(schema(settings)).internal())
}
