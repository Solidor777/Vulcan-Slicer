// SPDX-License-Identifier: AGPL-3.0-only
//! The step that cuts a model in two with a plane.

use std::borrow::Cow;

use glam::DVec3;
use vulcan_geom::Mesh;
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::CUT;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, Work,
};
use vulcan_graph::{Bodies, BodyRole, ChoiceOption, KindSchema, ParamType, ParamValues, Value};
use vulcan_shape::plane::cut;

use crate::boolean::NOT_CLOSED;
use crate::made;

#[cfg(test)]
mod tests;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 1] = [(MISSES, "The plane does not cut the model.")];

const MISSES: &str = "ops.plane_misses";

/// The Cut step.
pub(crate) struct Cut {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Cut {
    pub(crate) fn new() -> Cut {
        let option = |id: &str, label: &str| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        };
        let sides = ParamType::Choice {
            options: vec![
                option("this", "This side"),
                option("other", "Other side"),
                option("both", "Both"),
            ],
        };
        let defs = vec![
            made::mark_def(),
            made::def(
                "at",
                "At",
                ParamType::Point3,
                Value::Point3(DVec3::ZERO),
                "A point of the plane, in the model's own coordinates.",
            ),
            made::def(
                "normal",
                "Normal",
                ParamType::Point3,
                Value::Point3(DVec3::Z),
                "The direction square to the plane, of length 1.",
            ),
            made::def(
                "keep",
                "Keep",
                sides,
                Value::Choice("both".to_owned()),
                "This side is the one the normal points away from.",
            ),
        ];
        Cut {
            schema: made::kind(CUT, "Cut", defs),
            inputs: [made::input("input", "Input", InputFrom::Step)],
        }
    }
}

impl StepType for Cut {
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

impl ShapeStep for Cut {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Nothing
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        let point = |id: &str, start: DVec3| match call.settings.get(&name(id)) {
            Some(Value::Point3(point)) => *point,
            _ => start,
        };
        let at = point("at", DVec3::ZERO);
        let normal = point("normal", DVec3::Z).normalize();
        let (halves, used) = made::or_repaired(input, call.context, |input| {
            let meshes: Vec<(&Mesh, bool)> = made::shape_bodies(input)
                .map(|body| (&*body.mesh, body.role == BodyRole::Infill))
                .collect();
            cut(&meshes, at, normal, call.context)
        })
        .map_err(|error| made::failed(error, NOT_CLOSED))?;
        if halves.this.is_empty() || halves.other.is_empty() {
            return Err(StepError::Failed(made::message(MISSES)));
        }
        call.context.set_progress(0.9);
        let mark = made::mark(call.settings);
        let side = |pieces| made::bodies(pieces, &[&used], mark, input.frame);
        let mut warnings = Vec::new();
        if matches!(used, Cow::Owned(_)) {
            warnings.push(made::message(made::REPAIRED_COPY));
        }
        let (mut bodies, spare, facts) = match call.settings.get(&name("keep")) {
            Some(Value::Choice(keep)) if keep == "this" => {
                (side(halves.this), Vec::new(), "This side kept")
            }
            Some(Value::Choice(keep)) if keep == "other" => {
                (side(halves.other), Vec::new(), "Other side kept")
            }
            _ => (side(halves.this), side(halves.other), "Cut in two"),
        };
        bodies.extend(made::passed_on(input));
        call.context.set_progress(1.0);
        Ok(StepOutput {
            bodies: Bodies {
                bodies,
                spare,
                supports: input.supports.clone(),
                frame: input.frame,
            },
            facts: facts.to_owned(),
            warnings,
            places: Vec::new(),
        })
    }
}
