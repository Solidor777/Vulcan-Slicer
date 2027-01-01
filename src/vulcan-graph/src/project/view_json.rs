// SPDX-License-Identifier: GPL-3.0-only
//! The view entry to and from JSON.
//!
//! The entry is `{"active": "top", "cameras": {"free": POSE, ...}, "shown": [[model, step], ...],
//! "templates": [step, ...], "open_folds": [fold, ...], "layer": null, "layer_from": null, "section": null}`. A section is `{"axis": "layers",
//! "at_mm": 12.5}`, with the axis `"layers"`, `"x"` or `"y"`. A pose is `{"eye": [x, y, z], "target": [x, y, z], "up": [x, y, z],
//! "projection": "perspective", "fov": 0.78}` or the same with
//! `"projection": "orthographic"` and `"height": 2000`. Points and `height` are millimetres and
//! `fov` is radians.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value as Json, json};
use vulcan_geom::view::{CameraPose, Projection, ViewCamera};

use super::values::{object_id, point, point_from_json};
use super::{Section, SectionAxis, ViewState};
use crate::ObjectId;

/// The name of the view entry.
pub(super) const ENTRY: &str = "view.json";

/// The JSON form of one pose.
fn pose_to_json(pose: &CameraPose) -> Json {
    let (projection, key, value) = match pose.projection {
        Projection::Perspective { fov_y } => ("perspective", "fov", fov_y),
        Projection::Orthographic { height } => ("orthographic", "height", height),
    };
    json!({
        "eye": point(pose.eye),
        "target": point(pose.target),
        "up": point(pose.up),
        "projection": projection,
        key: value,
    })
}

/// Reads one pose, or `None` when it cannot drive a camera.
fn pose_from_json(json: &Json) -> Option<CameraPose> {
    let projection = match json["projection"].as_str()? {
        "perspective" => Projection::Perspective {
            fov_y: json["fov"].as_f64()?,
        },
        "orthographic" => Projection::Orthographic {
            height: json["height"].as_f64()?,
        },
        _ => return None,
    };
    let pose = CameraPose {
        eye: point_from_json(&json["eye"])?,
        target: point_from_json(&json["target"])?,
        up: point_from_json(&json["up"])?,
        projection,
    };
    pose.check().ok()?;
    Some(pose)
}

/// The axes of a section and their names in the file.
const AXES: [(SectionAxis, &str); 3] = [
    (SectionAxis::Layers, "layers"),
    (SectionAxis::X, "x"),
    (SectionAxis::Y, "y"),
];

fn section_to_json(section: Section) -> Json {
    let axis = AXES.iter().find(|(axis, _)| *axis == section.axis);
    json!({
        "axis": axis.map(|(_, name)| name),
        "at_mm": section.at_mm,
    })
}

fn section_from_json(json: &Json) -> Option<Section> {
    let name = json["axis"].as_str()?;
    let &(axis, _) = AXES.iter().find(|(_, known)| *known == name)?;
    Some(Section {
        axis,
        at_mm: json["at_mm"].as_f64()?,
    })
}

/// The JSON form of `view`.
pub(super) fn to_json(view: &ViewState) -> Json {
    let cameras: Map<String, Json> = view
        .cameras
        .iter()
        .map(|(camera, pose)| (camera.id().to_owned(), pose_to_json(pose)))
        .collect();
    let shown: Vec<_> = view
        .shown
        .iter()
        .map(|(model, step)| [model.raw(), step.raw()])
        .collect();
    let templates: Vec<_> = view.templates.iter().map(|step| step.raw()).collect();
    let open_folds: Vec<_> = view.open_folds.iter().map(|fold| fold.raw()).collect();
    json!({
        "active": view.active.id(),
        "cameras": cameras,
        "shown": shown,
        "templates": templates,
        "open_folds": open_folds,
        "layer": view.layer_chosen.then_some(view.layer),
        "layer_from": view.layer_from,
        "section": view.section.map(section_to_json),
    })
}

/// Reads a view, or `None` when it cannot be read.
pub(super) fn from_json(json: &Json) -> Option<ViewState> {
    let cameras = json["cameras"]
        .as_object()?
        .iter()
        .map(|(id, pose)| Some((ViewCamera::from_id(id)?, pose_from_json(pose)?)))
        .collect::<Option<BTreeMap<_, _>>>()?;
    let shown = json["shown"]
        .as_array()?
        .iter()
        .map(|pair| Some((object_id(&pair[0])?, object_id(&pair[1])?)))
        .collect::<Option<BTreeMap<ObjectId, ObjectId>>>()?;
    let templates = match &json["templates"] {
        Json::Null => BTreeSet::new(),
        steps => steps
            .as_array()?
            .iter()
            .map(object_id)
            .collect::<Option<BTreeSet<_>>>()?,
    };
    let open_folds = json["open_folds"]
        .as_array()?
        .iter()
        .map(object_id)
        .collect::<Option<BTreeSet<_>>>()?;
    let section = match &json["section"] {
        Json::Null => None,
        section => Some(section_from_json(section)?),
    };
    let layer_from = match &json["layer_from"] {
        Json::Null => None,
        layer => Some(u32::try_from(layer.as_u64()?).ok()?),
    };
    let layer = match &json["layer"] {
        Json::Null => None,
        layer => Some(u32::try_from(layer.as_u64()?).ok()?),
    };
    Some(ViewState {
        layer: layer.unwrap_or(0),
        layer_chosen: layer.is_some(),
        layer_from,
        section,
        active: ViewCamera::from_id(json["active"].as_str()?)?,
        cameras,
        shown,
        templates,
        open_folds,
    })
}
