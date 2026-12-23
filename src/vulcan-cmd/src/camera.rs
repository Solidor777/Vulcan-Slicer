// SPDX-License-Identifier: AGPL-3.0-only
//! The command that stores where a camera of the views stands. It changes what the project file
//! keeps about the views and is not an edit: it makes no history entry.

use std::f64::consts::FRAC_PI_4;

use glam::DVec3;
use vulcan_geom::view::{CameraPose, Projection, ViewCamera};
use vulcan_graph::{ChoiceOption, ParamDef, ParamSchema, ParamType, Unit};

use crate::command::plain;
use crate::{
    CommandContext, CommandDef, CommandError, CommandId, Mod, ParamName, ParamValues, Registrar,
    RegistryError, Value,
};

/// Registers `camera.set`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CameraMod;

impl Mod for CameraMod {
    fn namespace(&self) -> &str {
        "camera"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let id = CommandId::parse("camera.set").expect("a built-in command id is valid");
        let command = CommandDef::new(id, "Set camera", set)
            .with_params(schema())
            .internal();
        registrar.command(command)
    }
}

fn name(text: &str) -> ParamName {
    ParamName::new(text).expect("a built-in parameter name is valid")
}

fn def(id: &str, label: &str, ty: ParamType, default: Option<Value>, help: &str) -> ParamDef {
    ParamDef {
        name: name(id),
        label: label.to_owned(),
        help: help.to_owned(),
        ty,
        default,
    }
}

fn choice<'a>(ids: impl IntoIterator<Item = &'a str>) -> ParamType {
    let options = ids
        .into_iter()
        .map(|id| ChoiceOption {
            id: id.to_owned(),
            label: id.to_owned(),
        })
        .collect();
    ParamType::Choice { options }
}

fn schema() -> ParamSchema {
    let number = |unit| ParamType::Number {
        unit,
        min: f64::MIN,
        max: f64::MAX,
    };
    let point = |id, label, help| def(id, label, ParamType::Point3, None, help);
    let value = |value, unit| Some(Value::Number { value, unit });
    ParamSchema::new(vec![
        def(
            "camera",
            "Camera",
            choice(ViewCamera::ALL.map(ViewCamera::id)),
            None,
            "The camera that is looked through from now on.",
        ),
        point("eye", "Eye", "Where the camera stands."),
        point("target", "Target", "The point looked at."),
        point("up", "Up", "The up direction."),
        point("pivot", "Pivot", "The point the camera orbits."),
        def(
            "projection",
            "Projection",
            choice(["perspective", "orthographic"]),
            None,
            "How the camera projects.",
        ),
        def(
            "fov",
            "Field of view",
            number(Unit::Radian),
            value(FRAC_PI_4, Unit::Radian),
            "The vertical field of view of a perspective camera.",
        ),
        def(
            "height",
            "Height",
            number(Unit::Millimetre),
            value(1000.0, Unit::Millimetre),
            "The height an orthographic camera sees.",
        ),
    ])
    .expect("the camera settings are valid")
    .grouped_as_options()
}

fn set(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let text = |id: &str| match params.get(&name(id)) {
        Some(Value::Choice(choice)) => choice.as_str(),
        _ => "",
    };
    let point = |id: &str| match params.get(&name(id)) {
        Some(Value::Point3(point)) => *point,
        _ => DVec3::ZERO,
    };
    let number = |id: &str| match params.get(&name(id)) {
        Some(Value::Number { value, .. }) => *value,
        _ => 0.0,
    };
    let projection = if text("projection") == "perspective" {
        Projection::Perspective {
            fov_y: number("fov"),
        }
    } else {
        Projection::Orthographic {
            height: number("height"),
        }
    };
    let pose = CameraPose {
        eye: point("eye"),
        target: point("target"),
        up: point("up"),
        pivot: point("pivot"),
        projection,
    };
    pose.check().map_err(|fault| {
        CommandError::Failed(plain(format!("This camera cannot be used: {fault}.")))
    })?;
    let Some(camera) = ViewCamera::from_id(text("camera")) else {
        return Ok(());
    };
    let mut view = context.session().view_state().clone();
    view.active = camera;
    view.cameras.insert(camera, pose);
    context.set_view_state(view);
    Ok(())
}
