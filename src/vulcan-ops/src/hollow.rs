// SPDX-License-Identifier: AGPL-3.0-only
//! The step that empties a model and leaves a wall.

use std::borrow::Cow;

use glam::DAffine3;
use vulcan_geom::repair::Shells;
use vulcan_geom::{INSIDE, Mesh};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::HOLLOW;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, Work,
};
use vulcan_graph::{
    Bodies, BodyRole, ChoiceOption, KindSchema, ParamType, ParamValues, Unit, Value,
};
use vulcan_shape::hollow::{Hollowed, hollow};
use vulcan_shape::infill::{InfillPattern, InfillSettings, infill};
use vulcan_shape::{Piece, PieceKind, ShapeError};
use vulcan_task::{Cancelled, TaskContext};

use crate::made;
use crate::supports::volume_mm3;

#[cfg(test)]
mod tests;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 3] = [
    (
        NOTHING_HOLLOWED,
        "Nothing was hollowed: no part is thicker than two walls.",
    ),
    (COARSER, "Wall measured in steps of {step} mm"),
    (NOT_CLOSED, "This model is not closed. Add a Repair step."),
];

const NOTHING_HOLLOWED: &str = "ops.nothing_hollowed";
const COARSER: &str = "ops.wall_coarser";
const NOT_CLOSED: &str = "ops.hollow_not_closed";

/// The wall a new step leaves, mm.
const WALL_MM: f64 = 2.0;

/// The cell of the pattern of a new step, mm.
const CELL_MM: f64 = 8.0;

/// The amount of the pattern of a new step, as a share of the cavity.
const AMOUNT: f64 = 0.25;

/// The Hollow step.
pub(crate) struct Hollow {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Hollow {
    pub(crate) fn new() -> Hollow {
        let wall = ParamType::Number {
            unit: Unit::Millimetre,
            min: 0.3,
            max: 20.0,
        };
        let option = |id: &str, label: &str| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        };
        let patterns = ParamType::Choice {
            options: vec![
                option("none", "None"),
                option("honeycomb", "Honeycomb"),
                option("grid", "Grid"),
                option("struts", "Struts"),
            ],
        };
        let cell = ParamType::Number {
            unit: Unit::Millimetre,
            min: 3.0,
            max: 50.0,
        };
        let amount = ParamType::Number {
            unit: Unit::Dimensionless,
            min: 0.05,
            max: 0.9,
        };
        let defs = vec![
            made::mark_def(),
            made::def(
                "wall",
                "Wall",
                wall,
                Value::mm(WALL_MM),
                "How thick the shell of the hollow model is. Too thin can break.",
            ),
            made::def(
                "pattern",
                "Pattern inside",
                patterns,
                Value::Choice("none".to_owned()),
                "A lattice inside that stiffens the hollow model; None leaves it empty.",
            ),
            made::def(
                "cell",
                "Cell size",
                cell,
                Value::mm(CELL_MM),
                "How big each cell of the lattice is.",
            ),
            made::def(
                "amount",
                "Amount",
                amount,
                Value::Number {
                    value: AMOUNT,
                    unit: Unit::Dimensionless,
                },
                "How much of the hollow the lattice is made for; 1 is all of it.",
            ),
        ];
        Hollow {
            schema: made::kind(HOLLOW, "Hollow", defs),
            inputs: [made::input("input", "Input", InputFrom::Step)],
        }
    }
}

impl StepType for Hollow {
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

impl ShapeStep for Hollow {
    fn reads(&self, settings: &ParamValues) -> PlacementUse {
        // The cells of a pattern stand upright on the plate.
        if pattern(settings).is_some() {
            PlacementUse::SizeAndUp
        } else {
            PlacementUse::Size
        }
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        let wall_mm = made::number(call.settings, "wall", WALL_MM);
        let (hollowed, used) = made::or_repaired(input, call.context, |input| {
            let meshes: Vec<&Mesh> = made::shape_bodies(input).map(|body| &*body.mesh).collect();
            // The wall is measured from an open surface too, and the cavity runs out of the
            // opening, so an open shell is refused here.
            for mesh in &meshes {
                if Shells::of(mesh, call.context)?.closed.contains(&false) {
                    return Err(ShapeError::NotClosed);
                }
            }
            hollow(&meshes, call.size, wall_mm, call.context)
        })
        .map_err(|error| made::failed(error, NOT_CLOSED))?;
        call.context.set_progress(0.9);
        let mark = made::mark(call.settings);
        let volume = volume_mm3(&hollowed.cavity, &DAffine3::from_scale(call.size)).abs();
        let mut warnings = Vec::new();
        if matches!(used, Cow::Owned(_)) {
            warnings.push(made::message(made::REPAIRED_COPY));
        }
        let mut facts = if hollowed.cavity.is_empty() {
            warnings.push(made::message(NOTHING_HOLLOWED));
            "No cavity".to_owned()
        } else {
            format!("Cavity of {:.1} ml, wall {wall_mm} mm", volume / 1000.0)
        };
        if hollowed.coarser {
            let step = (hollowed.cell_mm * 100.0).round() / 100.0;
            let coarser = made::message(COARSER);
            warnings.push(coarser.with_arg(name("step"), Value::Text(step.to_string())));
        }
        let filling = match pattern(call.settings) {
            Some(settings) if !hollowed.cavity.is_empty() => {
                let filling = infill(
                    &hollowed.cavity,
                    call.size,
                    call.up,
                    &settings,
                    call.context,
                )
                .map_err(|error| made::failed(error, NOT_CLOSED))?;
                let volume = volume_mm3(&filling, &DAffine3::from_scale(call.size)).abs();
                facts.push_str(&format!(", pattern of {:.1} ml", volume / 1000.0));
                Some(filling)
            }
            _ => None,
        };
        let mut bodies = emptied(&used, hollowed, mark, call.context)?;
        if let Some(mesh) = filling.filter(|mesh| !mesh.is_empty()) {
            let piece = Piece {
                kind: PieceKind::Infill,
                from: vec![None; mesh.faces.len()],
                mesh,
            };
            let filled = made::bodies(vec![piece], &[&used], mark | INSIDE, input.frame);
            bodies.bodies.extend(filled);
        }
        call.context.set_progress(1.0);
        Ok(StepOutput {
            bodies,
            facts,
            warnings,
            places: Vec::new(),
        })
    }
}

/// What the settings ask to stand in the cavity, or `None` for nothing.
fn pattern(settings: &ParamValues) -> Option<InfillSettings> {
    let pattern = match settings.get(&name("pattern")) {
        Some(Value::Choice(id)) if id == "honeycomb" => InfillPattern::Honeycomb,
        Some(Value::Choice(id)) if id == "grid" => InfillPattern::Grid,
        Some(Value::Choice(id)) if id == "struts" => InfillPattern::Struts,
        _ => return None,
    };
    Some(InfillSettings {
        pattern,
        cell_mm: made::number(settings, "cell", CELL_MM),
        amount: made::number(settings, "amount", AMOUNT),
    })
}

/// `input` with the cavity of `hollowed`, and with its outside where that was made anew.
fn emptied(
    input: &Bodies,
    hollowed: Hollowed,
    mark: u32,
    context: &TaskContext,
) -> Result<Bodies, Cancelled> {
    let mut bodies = Vec::new();
    match hollowed.part {
        None => bodies.clone_from(&input.bodies),
        Some((mesh, from)) => {
            let part = Piece {
                kind: PieceKind::Part,
                mesh,
                from,
            };
            bodies = made::bodies(vec![part], &[input], mark, input.frame);
            // The new outside stands for the bodies that face outwards; the others stay.
            for body in &input.bodies {
                let six_volume: f32 = Shells::of(&body.mesh, context)?.six_volume.iter().sum();
                if body.role == BodyRole::Support || six_volume < 0.0 {
                    bodies.push(body.clone());
                }
            }
        }
    }
    if !hollowed.cavity.is_empty() {
        let cavity = Piece {
            kind: PieceKind::Cavity,
            from: vec![None; hollowed.cavity.faces.len()],
            mesh: hollowed.cavity,
        };
        bodies.extend(made::bodies(
            vec![cavity],
            &[input],
            mark | INSIDE,
            input.frame,
        ));
    }
    Ok(Bodies {
        bodies,
        spare: Vec::new(),
        supports: input.supports.clone(),
        frame: input.frame,
    })
}
