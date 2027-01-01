// SPDX-License-Identifier: AGPL-3.0-only
//! The step that joins a model with another, subtracts the other or keeps what both hold.

use std::borrow::Cow;

use glam::DVec3;
use vulcan_geom::{Box3, Mesh};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::BOOLEAN;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, Work,
};
use vulcan_graph::{Bodies, ChoiceOption, KindSchema, ParamType, ParamValues, Unit, Value};
use vulcan_shape::larger::larger;
use vulcan_shape::solid::{Solid, crosses};
use vulcan_shape::{PieceKind, ShapeError};
use vulcan_task::TaskContext;

use crate::made;

#[cfg(test)]
mod tests;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 5] = [
    (NOTHING_LEFT, "Nothing is left of the model."),
    (NOT_CLOSED, "This model is not closed. Add a Repair step."),
    (CUTTER_NOT_CLOSED, "The model it cuts with is not closed."),
    (
        CROSSES,
        "This model crosses itself, so the cut may be wrong there.",
    ),
    (
        CUTTER_REPAIRED,
        "The model it cuts with was not closed, so a repaired copy of it was used.",
    ),
];

const NOTHING_LEFT: &str = "ops.nothing_left";
/// The key of the message for a model that a cut needs closed.
pub(crate) const NOT_CLOSED: &str = "ops.cut_not_closed";
const CUTTER_NOT_CLOSED: &str = "ops.cutter_not_closed";
const CROSSES: &str = "ops.crosses_itself";
const CUTTER_REPAIRED: &str = "ops.cutter_repaired";

/// The least gap beyond the clearance that the facts tell, mm.
const TOLD_OVER_MM: f64 = 0.03;

/// What the step does with the other model.
#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Join,
    Subtract,
    Intersect,
}

/// The Boolean step.
pub(crate) struct Boolean {
    schema: KindSchema,
    inputs: [InputDef; 2],
}

impl Boolean {
    pub(crate) fn new() -> Boolean {
        let option = |id: &str, label: &str| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        };
        let operations = ParamType::Choice {
            options: vec![
                option("join", "Join"),
                option("subtract", "Subtract"),
                option("intersect", "Intersect"),
            ],
        };
        let clearance = ParamType::Number {
            unit: Unit::Millimetre,
            min: 0.0,
            max: 5.0,
        };
        let defs = vec![
            made::mark_def(),
            made::def(
                "do",
                "Operation",
                operations,
                Value::Choice("subtract".to_owned()),
                "Whether to add the other model, cut it away, or keep only where they overlap.",
            ),
            made::def(
                "clearance",
                "Clearance",
                clearance,
                Value::mm(0.0),
                "Extra room left around the other model when cutting it away.",
            ),
        ];
        Boolean {
            schema: made::kind(BOOLEAN, "Boolean", defs),
            inputs: [
                made::input("input", "Input", InputFrom::Step),
                made::input("with", "With", InputFrom::Model),
            ],
        }
    }
}

impl StepType for Boolean {
    fn schema(&self) -> &KindSchema {
        &self.schema
    }

    fn version(&self) -> u32 {
        1
    }

    fn inputs(&self) -> &[InputDef] {
        &self.inputs
    }

    fn makes(&self) -> Carries {
        Carries::Bodies
    }

    fn work(&self) -> Work<'_> {
        Work::Shape(self)
    }
}

impl ShapeStep for Boolean {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Size
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let [Some(input), Some(other)] = call.inputs else {
            unreachable!("a step runs only with its needed inputs");
        };
        let operation = match call.settings.get(&name("do")) {
            Some(Value::Choice(id)) if id == "join" => Operation::Join,
            Some(Value::Choice(id)) if id == "intersect" => Operation::Intersect,
            _ => Operation::Subtract,
        };
        let clearance = match operation {
            Operation::Subtract => made::number(call.settings, "clearance", 0.0),
            Operation::Join | Operation::Intersect => 0.0,
        };
        let size = call.size;
        let ((own, model), input_used) = made::or_repaired(input, call.context, |input| {
            let own: Vec<Mesh> = made::shape_bodies(input)
                .map(|body| scaled(&body.mesh, size))
                .collect();
            let meshes: Vec<&Mesh> = own.iter().collect();
            let model = Solid::of(0, &meshes, call.context)?;
            Ok((own, model))
        })
        .map_err(|error| made::failed(error, NOT_CLOSED))?;
        let own: Vec<&Mesh> = own.iter().collect();
        call.context.set_progress(0.2);
        let ((theirs_sized, cutter, over_mm), other_used) =
            made::or_repaired(other, call.context, |other| {
                let mut theirs = brought(&input_used, other);
                if operation == Operation::Subtract {
                    theirs = outer(&theirs, call.context)?;
                }
                let theirs_sized: Vec<Mesh> =
                    theirs.iter().map(|mesh| scaled(mesh, size)).collect();
                let (cutter, over_mm) = if clearance > 0.0 {
                    let near = bounds(own.iter().copied()).unwrap_or(Box3 {
                        min: DVec3::ZERO,
                        max: DVec3::ZERO,
                    });
                    let cutter: Vec<&Mesh> = theirs.iter().collect();
                    let larger = larger(1, &cutter, size, clearance, &near, call.context)?;
                    (larger.solid, larger.over_mm)
                } else {
                    let cutter: Vec<&Mesh> = theirs_sized.iter().collect();
                    (Solid::of(1, &cutter, call.context)?, 0.0)
                };
                Ok((theirs_sized, cutter, over_mm))
            })
            .map_err(|error| made::failed(error, CUTTER_NOT_CLOSED))?;
        call.context.set_progress(0.6);

        let mut warnings = Vec::new();
        if matches!(input_used, Cow::Owned(_)) {
            warnings.push(made::message(made::REPAIRED_COPY));
        }
        if matches!(other_used, Cow::Owned(_)) {
            warnings.push(made::message(CUTTER_REPAIRED));
        }
        if let Some(near) = bounds(&theirs_sized) {
            let near = Box3 {
                min: near.min - DVec3::splat(clearance),
                max: near.max + DVec3::splat(clearance),
            };
            for body in &own {
                if crosses(body, &near, call.context)? {
                    warnings.push(made::message(CROSSES));
                    break;
                }
            }
        }

        let result = match operation {
            Operation::Join => model.join(&cutter, call.context),
            Operation::Subtract => model.subtract(&cutter, call.context),
            Operation::Intersect => model.intersect(&cutter, call.context),
        }
        .map_err(|error| made::failed(error, NOT_CLOSED))?;
        if result.is_empty() {
            return Err(StepError::Failed(made::message(NOTHING_LEFT)));
        }
        call.context.set_progress(0.8);
        let mut pieces = result
            .pieces(call.context)
            .map_err(|error| made::failed(error, NOT_CLOSED))?;
        for piece in &mut pieces {
            for corner in &mut piece.mesh.vertices {
                *corner = (corner.as_dvec3() / size).as_vec3();
            }
        }
        let mark = made::mark(call.settings);
        let mut bodies = made::bodies(pieces, &[&input_used, &other_used], mark, input.frame);
        bodies.extend(made::passed_on(input));
        call.context.set_progress(1.0);

        let facts = if over_mm >= TOLD_OVER_MM {
            // Rounded up, so that the gap told is never too small.
            let over = (over_mm * 100.0).ceil() / 100.0;
            format!("The hole may be up to {over} mm wider than asked")
        } else {
            match operation {
                Operation::Join => "Joined",
                Operation::Subtract => "Subtracted",
                Operation::Intersect => "Intersected",
            }
            .to_owned()
        };
        Ok(StepOutput {
            bodies: Bodies {
                bodies,
                spare: Vec::new(),
                supports: input.supports.clone(),
                frame: input.frame,
            },
            facts,
            warnings,
            places: Vec::new(),
        })
    }
}

/// The meshes of the model `other` in the imported coordinates of `input`.
fn brought(input: &Bodies, other: &Bodies) -> Vec<Mesh> {
    made::shape_bodies(other)
        .map(|body| {
            let into = input.frame.inverse() * body.placement;
            let mut mesh = Mesh::clone(&body.mesh);
            for corner in &mut mesh.vertices {
                *corner = into.transform_point3(corner.as_dvec3()).as_vec3();
            }
            mesh
        })
        .collect()
}

/// The outward shells of a cutter, without its cavities and what stands in them, so that the whole
/// room it takes is cut.
fn outer(cutter: &[Mesh], task: &TaskContext) -> Result<Vec<Mesh>, ShapeError> {
    let meshes: Vec<&Mesh> = cutter.iter().collect();
    let pieces = Solid::of(1, &meshes, task)?.pieces(task)?;
    Ok(pieces
        .into_iter()
        .filter(|piece| piece.kind == PieceKind::Part)
        .map(|piece| piece.mesh)
        .collect())
}

/// The mesh in sized coordinates.
fn scaled(mesh: &Mesh, size: DVec3) -> Mesh {
    let mut mesh = mesh.clone();
    for corner in &mut mesh.vertices {
        *corner = (corner.as_dvec3() * size).as_vec3();
    }
    mesh
}

/// The box around all the meshes.
fn bounds<'a>(meshes: impl IntoIterator<Item = &'a Mesh>) -> Option<Box3> {
    meshes
        .into_iter()
        .filter_map(Mesh::bounds)
        .reduce(Box3::union)
}
