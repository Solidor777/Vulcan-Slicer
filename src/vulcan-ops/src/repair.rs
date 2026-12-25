// SPDX-License-Identifier: AGPL-3.0-only
//! The step that closes a broken mesh.

use std::sync::Arc;

use vulcan_geom::repair::{RepairError, RepairSettings, Repaired, repair};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::REPAIR;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, Work,
};
use vulcan_graph::{
    Bodies, Body, BodyRole, KindId, KindSchema, Message, ParamDef, ParamSchema, ParamType,
    ParamValues, Unit, Value,
};

use vulcan_task::TaskContext;

use crate::import::grouped;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 2] = [
    (
        STILL_OPEN,
        "Could not close this model: {count} open edges are left. The model was not changed.",
    ),
    (
        STILL_OPEN_ONE,
        "Could not close this model: 1 open edge is left. The model was not changed.",
    ),
];

/// The key of the message for a mesh that cannot be closed.
pub(crate) const STILL_OPEN: &str = "ops.still_open";

/// The key of that message when one open edge is left.
pub(crate) const STILL_OPEN_ONE: &str = "ops.still_open_one";

/// How far apart corners may be and still be joined, unless the step says otherwise.
const JOIN_DISTANCE_MM: f64 = 0.01;

/// The Repair step.
pub(crate) struct Repair {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Repair {
    pub(crate) fn new() -> Repair {
        let def = |id: &str, label: &str, ty, default, help: &str| ParamDef {
            name: name(id),
            label: label.to_owned(),
            ty,
            default: Some(default),
            help: help.to_owned(),
        };
        let distance = ParamType::Number {
            unit: Unit::Millimetre,
            min: 0.0,
            max: 1.0,
        };
        let start = Value::Number {
            value: JOIN_DISTANCE_MM,
            unit: Unit::Millimetre,
        };
        let params = ParamSchema::new(vec![
            def(
                "join_distance",
                "Join distance",
                distance,
                start,
                "Corners this close to each other or to an open edge are joined.",
            ),
            def(
                "fill_holes",
                "Fill holes",
                ParamType::Bool,
                Value::Bool(true),
                "Close the holes that are left with new triangles.",
            ),
        ])
        .expect("the Repair schema is valid");
        Repair {
            schema: KindSchema {
                id: KindId::parse(REPAIR).expect("a built-in kind id is valid"),
                label: "Repair".to_owned(),
                params,
            },
            inputs: [InputDef {
                name: name("input"),
                label: "Input".to_owned(),
                needed: true,
                carries: Carries::Bodies,
                from: InputFrom::Step,
            }],
        }
    }
}

impl StepType for Repair {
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

impl ShapeStep for Repair {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Nothing
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        mend(input, call.settings, call.context)
    }
}

/// What the step makes of `input` with `settings`: the parts repaired, the other bodies as they
/// are.
fn mend(
    input: &Bodies,
    settings: &ParamValues,
    context: &TaskContext,
) -> Result<StepOutput, StepError> {
    let repairing = RepairSettings {
        join_distance_mm: match settings.get(&name("join_distance")) {
            Some(Value::Number { value, .. }) => *value,
            _ => JOIN_DISTANCE_MM,
        },
        fill_holes: settings.get(&name("fill_holes")) != Some(&Value::Bool(false)),
    };
    let mut bodies = Vec::new();
    let mut done = Vec::new();
    let mut marks = Vec::new();
    for body in &input.bodies {
        // Cavities and infill are made closed, and supports are built by the step that
        // describes them.
        if body.role != BodyRole::Part {
            bodies.push(body.clone());
            continue;
        }
        match repair(&body.mesh, &repairing, context) {
            Ok(mut repaired) => {
                bodies.push(Body {
                    mesh: Arc::new(std::mem::take(&mut repaired.mesh)),
                    placement: body.placement,
                    role: body.role,
                    skin: body.skin.clone(),
                });
                done.push(repaired);
            }
            Err(RepairError::Cancelled) => return Err(StepError::Cancelled),
            Err(RepairError::StillOpen { edges }) => {
                let place = body.placement.as_affine3();
                marks.extend(
                    edges
                        .into_iter()
                        .map(|edge| edge.map(|end| place.transform_point3(end))),
                );
            }
        }
    }
    if !marks.is_empty() {
        let why = still_open(marks.len());
        return Err(StepError::FailedAt { why, marks });
    }
    Ok(StepOutput {
        bodies: Bodies {
            bodies,
            spare: Vec::new(),
            supports: input.supports.clone(),
            frame: input.frame,
        },
        facts: facts(&done),
        warnings: Vec::new(),
        places: Vec::new(),
    })
}

/// The message for a mesh with `edges` open edges left.
fn still_open(edges: usize) -> Message {
    let key = if edges == 1 {
        STILL_OPEN_ONE
    } else {
        STILL_OPEN
    };
    let why = Message::parse(key).expect("a built-in message key is valid");
    if edges == 1 {
        why
    } else {
        why.with_arg(name("count"), Value::Int(edges as i64))
    }
}

/// What the repair of all bodies did, in numbers.
fn facts(done: &[Repaired]) -> String {
    type Count = fn(&Repaired) -> usize;
    let counts: [(Count, &str, &str); 5] = [
        (|one| one.holes_filled, "hole filled", "holes filled"),
        (|one| one.corners_joined, "corner joined", "corners joined"),
        (
            |one| one.faces_dropped,
            "triangle removed",
            "triangles removed",
        ),
        (|one| one.shells_dropped, "scrap removed", "scraps removed"),
        (|one| one.shells_turned, "shell turned", "shells turned"),
    ];
    let said: Vec<String> = counts
        .into_iter()
        .filter_map(|(count, one, many)| {
            let total: usize = done.iter().map(count).sum();
            let what = if total == 1 { one } else { many };
            (total > 0).then(|| format!("{} {what}", grouped(total as u64)))
        })
        .collect();
    if said.is_empty() {
        "Nothing to repair".to_owned()
    } else {
        said.join(", ")
    }
}

#[cfg(test)]
mod tests;
