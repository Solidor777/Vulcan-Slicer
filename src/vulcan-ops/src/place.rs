// SPDX-License-Identifier: AGPL-3.0-only
//! The step that moves, turns and scales a model.

use glam::{DAffine3, DVec3};
use vulcan_graph::built_in_name as name;
use vulcan_graph::frames::placement;
use vulcan_graph::scene::PLACE;
use vulcan_graph::step::{Carries, InputDef, InputFrom, PlacementStep, StepType, Work};
use vulcan_graph::{
    KindId, KindSchema, ParamDef, ParamSchema, ParamType, ParamValues, Unit, Value,
};

#[cfg(test)]
mod tests;

/// The Place step.
pub(crate) struct Place {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Place {
    pub(crate) fn new() -> Place {
        let def = |id: &str, label: &str, ty, default, help: &str| ParamDef {
            name: name(id),
            label: label.to_owned(),
            ty,
            default: Some(default),
            help: help.to_owned(),
        };
        let factor = |id: &str, label: &str, help: &str| {
            let ty = ParamType::Number {
                unit: Unit::Dimensionless,
                min: 0.0001,
                max: 10000.0,
            };
            def(id, label, ty, Value::number(1.0), help)
        };
        let params = ParamSchema::new(vec![
            def(
                "move",
                "Move",
                ParamType::Point3,
                Value::Point3(DVec3::ZERO),
                "How far the model is moved.",
            ),
            def(
                "turn",
                "Rotate",
                ParamType::Rotation,
                Value::Rotation(DVec3::ZERO),
                "Rotates about X, then Y, then Z.",
            ),
            factor("scale_x", "Scale X", "Factor along the model's own X."),
            factor("scale_y", "Scale Y", "Factor along the model's own Y."),
            factor("scale_z", "Scale Z", "Factor along the model's own Z."),
            def(
                "scale_linked",
                "Keep proportions",
                ParamType::Bool,
                Value::Bool(true),
                "Change the three factors together.",
            ),
            def(
                "pivot",
                "Pivot",
                ParamType::Point3,
                Value::Point3(DVec3::ZERO),
                "The point that turning and scaling keep still, in imported coordinates.",
            ),
        ])
        .expect("the Place schema is valid");
        Place {
            schema: KindSchema {
                id: KindId::parse(PLACE).expect("a built-in kind id is valid"),
                label: "Place".to_owned(),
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

impl StepType for Place {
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
        Work::Placement(self)
    }
}

impl PlacementStep for Place {
    fn matrix(&self, settings: &ParamValues, frame: DAffine3) -> DAffine3 {
        let factor = |id: &str| match settings.get(&name(id)) {
            Some(Value::Number { value, .. }) => *value,
            _ => 1.0,
        };
        let scale = DVec3::new(factor("scale_x"), factor("scale_y"), factor("scale_z"));
        placement(settings, scale, frame)
    }
}
