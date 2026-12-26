// SPDX-License-Identifier: AGPL-3.0-only
//! Confirming a place on a surface that has moved: it is looked for again where its step, or the
//! attachment, looks, and written where it is found.

use std::sync::Arc;

use glam::DVec3;
use vulcan_geom::Spot;
use vulcan_geom::anchor::{self, Surface};
use vulcan_geom::surface::SurfaceTree;
use vulcan_graph::built_in_name as name;
use vulcan_graph::eval::ShapeKey;
use vulcan_graph::scene;
use vulcan_graph::{Bodies, BodyRole, Item, ObjectId, ParamType, ParamValues, Value};
use vulcan_task::{Cancelled, Queue, TaskContext};

use super::{
    CHANGED, NO_ITEM, NO_SHAPE, NO_STEP, NOT_ATTACHED, chosen_model, given, items_of,
    model_setting, refusal,
};
use crate::command::{command_id, schema};
use crate::objects::{is_attached, optional, reference};
use crate::{
    CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, Registrar, RegistryError,
    Shapes,
};

/// The surfaces on which the places of one value of an item are looked for.
struct Look {
    /// The value of the item.
    value: &'static str,
    bodies: Arc<Bodies>,
    /// Plate millimetres per unit of each imported axis.
    size: DVec3,
}

impl Look {
    fn new(
        shapes: &dyn Shapes,
        model: ObjectId,
        step: ObjectId,
        value: &'static str,
    ) -> Result<Look, CommandError> {
        let frame = shapes.end_frame(model).matrix3;
        let size = DVec3::new(
            frame.x_axis.length(),
            frame.y_axis.length(),
            frame.z_axis.length(),
        );
        Ok(Look {
            value,
            bodies: shapes
                .bodies(model, Some(step))
                .map_err(CommandError::Failed)?,
            size,
        })
    }

    /// Writes into `item` each place where it is found on the parts. A place of a list that is
    /// not found leaves the list, and a single one stays as it is.
    fn confirm(&self, item: &mut Item, task: &TaskContext) -> Result<(), Cancelled> {
        let parts: Vec<_> = self
            .bodies
            .bodies
            .iter()
            .filter(|body| body.role == BodyRole::Part)
            .collect();
        let trees = parts
            .iter()
            .map(|body| SurfaceTree::new(&body.mesh, task))
            .collect::<Result<Vec<_>, _>>()?;
        let surfaces: Vec<Surface<'_>> = parts
            .iter()
            .zip(&trees)
            .map(|(body, tree)| Surface {
                mesh: &body.mesh,
                tree,
            })
            .collect();
        let found = |value: &Value| {
            let &Value::Spot { at, facing, origin } = value else {
                return None;
            };
            let spot = Spot { at, facing, origin };
            let Spot { at, facing, origin } = anchor::find(&surfaces, &spot, self.size)?.spot;
            Some(Value::Spot { at, facing, origin })
        };
        match item.values.get_mut(&name(self.value)) {
            Some(Value::List(spots)) => *spots = spots.iter().filter_map(found).collect(),
            Some(value) => {
                if let Some(new) = found(value) {
                    *value = new;
                }
            }
            None => {}
        }
        Ok(())
    }
}

/// Looks for the places of an item of a step, or of the model's attachment.
fn start(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let model = chosen_model(start.session, params)?;
    let document = start.session.editor().document();
    let shapes = start.shapes;
    let step = given(params, "step");
    let number = match params.get(&name("item")) {
        Some(Value::List(given)) => given.first(),
        _ => None,
    };
    let mut models = vec![model];
    let (record, setting, items, number, looks) = match (step, number) {
        (Some(step), Some(&Value::Int(number))) => {
            let chain = scene::steps_of(document, model);
            let input = chain
                .iter()
                .position(|&id| id == step)
                .and_then(|at| chain.get(at.checked_sub(1)?).copied())
                .ok_or_else(|| refusal(NO_STEP))?;
            let held = |id: &str| {
                let value = document.object(step).and_then(|step| step.value(&name(id)));
                matches!(value, Some(Value::Items(_)))
            };
            let setting = ["holes", "paint"]
                .into_iter()
                .find(|&id| held(id))
                .ok_or_else(|| refusal(NO_STEP))?;
            let items = items_of(document, step, setting);
            let item = items
                .iter()
                .find(|item| i64::from(item.number) == number)
                .ok_or_else(|| refusal(NO_ITEM))?;
            let value = if item.kind.as_str() == "stroke" {
                "spots"
            } else {
                "spot"
            };
            let look = Look::new(shapes, model, input, value)?;
            (step, setting, items, number, vec![look])
        }
        (None, None) => {
            let parent = match document
                .object(model)
                .and_then(|m| m.value(&name("parent")))
            {
                Some(&Value::Ref(Some(parent))) if is_attached(document, model) => parent,
                _ => return Err(refusal(NOT_ATTACHED)),
            };
            models.push(parent);
            let look = |model, value| {
                let end = scene::shape_end(document, model).ok_or_else(|| refusal(NO_SHAPE))?;
                Look::new(shapes, model, end, value)
            };
            let looks = vec![look(model, "here")?, look(parent, "there")?];
            let items = items_of(document, model, "attach");
            let number = items.iter().find(|item| item.on).map(|item| item.number);
            let number = i64::from(number.ok_or_else(|| refusal(NOT_ATTACHED))?);
            (model, "attach", items, number, looks)
        }
        _ => return Err(refusal(NO_ITEM)),
    };
    let keys = |shapes: &dyn Shapes, models: &[ObjectId]| -> Vec<Option<ShapeKey>> {
        models
            .iter()
            .map(|&model| shapes.shape_key(model))
            .collect()
    };
    let started = keys(shapes, &models);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            let mut confirmed = items.clone();
            for item in &mut confirmed {
                if i64::from(item.number) == number {
                    for look in &looks {
                        // A cancelled job's error is dropped with it.
                        look.confirm(item, task).map_err(|_| refusal(CHANGED))?;
                    }
                }
            }
            let finish: JobFinish = Box::new(move |context| {
                let document = context.session().editor().document();
                if items_of(document, record, setting) != items
                    || keys(context.shapes(), &models) != started
                {
                    return Err(refusal(CHANGED));
                }
                context
                    .edit(|edit| Ok(edit.set(record, &name(setting), Value::Items(confirmed))?))
            });
            Ok(finish)
        }),
    })
}

/// Registers the command that confirms a place.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let item = ParamType::Int {
        min: 1,
        max: i64::MAX,
    };
    let settings = vec![
        model_setting(),
        reference("step", "Step", "The step; empty for the attachment."),
        optional("item", "Item", item, "The number of the step's item."),
    ];
    registrar.command(
        CommandDef::job(command_id("shape.confirm_place"), "Confirm place", start)
            .with_params(schema(settings))
            .internal(),
    )
}
