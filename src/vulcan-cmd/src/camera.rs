// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that store where a camera of the views stands. They change what the project file
//! keeps about the views and are not edits: they make no history entry.

use std::f64::consts::FRAC_PI_4;

use glam::DVec3;
use vulcan_geom::view::{CameraPose, Projection, ViewCamera};
use vulcan_graph::built_in_name as name;
use vulcan_graph::project::ViewState;
use vulcan_graph::{ChoiceOption, ParamSchema, ParamType, Unit};

use crate::command::{plain, setting as def};
use crate::{
    CommandContext, CommandDef, CommandError, CommandId, Mod, ParamValues, Registrar,
    RegistryError, Value,
};

/// Registers `camera.set` and `camera.go_to`.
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
        registrar.command(command)?;
        let id = CommandId::parse("camera.go_to").expect("a built-in command id is valid");
        let at = def(
            "at",
            "Point",
            ParamType::Point3,
            None,
            "The point to look at, in world millimetres.",
        );
        let params = ParamSchema::new(vec![at])
            .expect("the settings of going to a point are valid")
            .grouped_as_options();
        let command = CommandDef::new(id, "Go to point", go_to)
            .with_params(params)
            .internal();
        registrar.command(command)
    }
}

/// How far from the point gone to the camera stands, millimetres.
const GO_TO_MM: f64 = 40.0;

/// Turns the active camera to look at a point from close by, along the direction it looks now.
pub(crate) fn go_to(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let Some(&Value::Point3(at)) = params.get(&name("at")) else {
        return Ok(());
    };
    let mut view = context.session().view_state().clone();
    aim(&mut view, at);
    context.set_view_state(view);
    Ok(())
}

/// Turns the active camera of `view` to look at `at`, world millimetres, as [`go_to`] does.
pub(crate) fn aim(view: &mut ViewState, at: DVec3) {
    let camera = view.active;
    // A camera that was never stored looks as a new free camera does.
    let pose = view
        .cameras
        .entry(camera)
        .or_insert_with(CameraPose::free_default);
    pose.eye = at - (pose.target - pose.eye).normalize() * GO_TO_MM;
    pose.target = at;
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
