// SPDX-License-Identifier: AGPL-3.0-only
//! The step that closes a broken mesh.

use std::sync::Arc;

use glam::DVec3;
use vulcan_geom::Mesh;
use vulcan_geom::repair::{RepairError, RepairSettings, Repaired, repair};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::REPAIR;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, Work,
};
use vulcan_graph::{
    Bodies, Body, BodyRole, KindSchema, Message, ParamType, ParamValues, Unit, Value,
};
use vulcan_shape::ShapeError;
use vulcan_shape::rebuild::rebuild;
use vulcan_task::TaskContext;

use crate::import::grouped;
use crate::made;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 3] = [
    (
        STILL_OPEN,
        "Could not close this model: {count} open edges are left. The model was not changed.",
    ),
    (
        STILL_OPEN_ONE,
        "Could not close this model: 1 open edge is left. The model was not changed.",
    ),
    (
        NOTHING_INSIDE,
        "This model encloses no space, so it cannot be drawn anew.",
    ),
];

const NOTHING_INSIDE: &str = "ops.nothing_inside";

/// The key of the message for a mesh that cannot be closed.
pub(crate) const STILL_OPEN: &str = "ops.still_open";

/// The key of that message when one open edge is left.
pub(crate) const STILL_OPEN_ONE: &str = "ops.still_open_one";

/// How far apart corners may be and still be joined, unless the step says otherwise.
const JOIN_DISTANCE_MM: f64 = 0.01;

/// The cell a new step draws a surface anew with, mm.
const FINENESS_MM: f64 = 0.1;

/// The Repair step.
pub(crate) struct Repair {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Repair {
    pub(crate) fn new() -> Repair {
        let distance = ParamType::Number {
            unit: Unit::Millimetre,
            min: 0.0,
            max: 1.0,
        };
        let fineness = ParamType::Number {
            unit: Unit::Millimetre,
            min: 0.02,
            max: 1.0,
        };
        let defs = vec![
            made::def(
                "join_distance",
                "Join distance",
                distance,
                Value::mm(JOIN_DISTANCE_MM),
                "Corners this close to each other or to an open edge are joined.",
            ),
            made::def(
                "fill_holes",
                "Fill holes",
                ParamType::Bool,
                Value::Bool(true),
                "Close the holes that are left with new triangles.",
            ),
            made::def(
                "rebuild",
                "Rebuild",
                ParamType::Bool,
                Value::Bool(false),
                "Draw the whole surface anew from what is inside and what is outside.",
            ),
            made::def(
                "fineness",
                "Fineness",
                fineness,
                Value::mm(FINENESS_MM),
                "The size of the steps a surface is drawn anew in.",
            ),
        ];
        Repair {
            schema: made::kind(REPAIR, "Repair", defs),
            inputs: [made::input("input", "Input", InputFrom::Step)],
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
    fn reads(&self, settings: &ParamValues) -> PlacementUse {
        if rebuilds(settings) {
            PlacementUse::Size
        } else {
            PlacementUse::Nothing
        }
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        if rebuilds(call.settings) {
            drawn_anew(input, call.settings, call.size, call.context)
        } else {
            mend(input, call.settings, call.context)
        }
    }
}

/// Whether the step draws the surface anew.
fn rebuilds(settings: &ParamValues) -> bool {
    settings.get(&name("rebuild")) == Some(&Value::Bool(true))
}

/// The parts and cavities of `input` drawn anew together, the other bodies as they are.
fn drawn_anew(
    input: &Bodies,
    settings: &ParamValues,
    size: DVec3,
    context: &TaskContext,
) -> Result<StepOutput, StepError> {
    let fineness_mm = made::number(settings, "fineness", FINENESS_MM);
    let (solid, kept): (Vec<Body>, Vec<Body>) = input
        .bodies
        .iter()
        .cloned()
        .partition(|body| matches!(body.role, BodyRole::Part | BodyRole::Cavity));
    let meshes: Vec<&Mesh> = solid.iter().map(|body| &*body.mesh).collect();
    let rebuilt = rebuild(&meshes, size, fineness_mm, context).map_err(|error| match error {
        ShapeError::NotClosed => StepError::Failed(made::message(NOTHING_INSIDE)),
        error => made::failed(error, NOTHING_INSIDE),
    })?;
    context.set_progress(0.9);
    let source = Bodies {
        bodies: solid,
        spare: Vec::new(),
        supports: None,
        frame: input.frame,
    };
    // Each new face names an old one and keeps its number, so no face takes a mark.
    let mut bodies = made::bodies(rebuilt.pieces, &[&source], 0, input.frame);
    bodies.extend(kept);
    // The distance is rounded up, so that it is never told too small.
    let off_mm = (rebuilt.off_mm * 100.0).ceil() / 100.0;
    let cell_mm = (rebuilt.cell_mm * 100.0).round() / 100.0;
    context.set_progress(1.0);
    Ok(StepOutput {
        bodies: Bodies {
            bodies,
            spare: Vec::new(),
            supports: input.supports.clone(),
            frame: input.frame,
        },
        facts: format!(
            "Drawn anew in steps of {cell_mm} mm; the new surface lies up to {off_mm} mm from the old one"
        ),
        warnings: Vec::new(),
        places: Vec::new(),
    })
}

/// How a step with `settings` mends a mesh.
fn repair_settings(settings: &ParamValues) -> RepairSettings {
    RepairSettings {
        join_distance_mm: made::number(settings, "join_distance", JOIN_DISTANCE_MM),
        fill_holes: settings.get(&name("fill_holes")) != Some(&Value::Bool(false)),
    }
}

/// `body` repaired, with its skin carried onto the new faces, and what the repair did.
fn repaired_body(
    body: &Body,
    settings: &RepairSettings,
    context: &TaskContext,
) -> Result<(Body, Repaired), RepairError> {
    let mut repaired = repair(&body.mesh, settings, context)?;
    let skin = body.skin.as_ref().map(|skin| {
        let from: Vec<Option<u32>> = repaired.from.iter().map(|&face| Some(face)).collect();
        Arc::new(skin.carried(&from))
    });
    let body = Body {
        mesh: Arc::new(std::mem::take(&mut repaired.mesh)),
        placement: body.placement,
        role: body.role,
        skin,
    };
    Ok((body, repaired))
}

/// `input` with its parts repaired with the starting settings of the step, for a step that needs a
/// closed mesh. Fails with [`ShapeError::NotClosed`] where a part cannot be closed.
pub(crate) fn repaired_copy(input: &Bodies, context: &TaskContext) -> Result<Bodies, ShapeError> {
    let settings = repair_settings(&ParamValues::new());
    let mut copy = input.clone();
    for body in &mut copy.bodies {
        if body.role == BodyRole::Part {
            *body = match repaired_body(body, &settings, context) {
                Ok((body, _)) => body,
                Err(RepairError::Cancelled) => return Err(ShapeError::Cancelled),
                Err(RepairError::StillOpen { .. }) => return Err(ShapeError::NotClosed),
            };
        }
    }
    Ok(copy)
}

/// What the step makes of `input` with `settings`: the parts repaired, the other bodies as they
/// are.
fn mend(
    input: &Bodies,
    settings: &ParamValues,
    context: &TaskContext,
) -> Result<StepOutput, StepError> {
    let repairing = repair_settings(settings);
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
        match repaired_body(body, &repairing, context) {
            Ok((body, repaired)) => {
                bodies.push(body);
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
