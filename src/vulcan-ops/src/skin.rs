// SPDX-License-Identifier: AGPL-3.0-only
//! The step that gives the surface of a model a skin.

use std::sync::Arc;

use glam::{DVec3, Vec3};
use vulcan_geom::anchor::Surface;
use vulcan_geom::skin::{Pattern, Skin, SkinSettings, hole_faces};
use vulcan_geom::{FaceSet, INSIDE, Mesh};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::SKIN;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, Work,
};
use vulcan_graph::{
    Bodies, Body, BodyRole, ChoiceOption, KindSchema, ParamType, ParamValues, Unit, Value,
};
use vulcan_task::{Cancelled, TaskContext};

use crate::made;
use crate::paint::{find_on, paint_marks, paint_setting};

#[cfg(test)]
mod tests;

/// The depth a new step has, mm.
const DEPTH_MM: f64 = 0.2;

/// The patterns, each with its setting's option and its name.
const PATTERNS: [(Pattern, &str, &str); 6] = [
    (Pattern::Classic, "classic", "Classic"),
    (Pattern::Perlin, "perlin", "Perlin"),
    (Pattern::Billow, "billow", "Billow"),
    (Pattern::Ridged, "ridged", "Ridged"),
    (Pattern::Cells, "cells", "Cells"),
    (Pattern::Ripple, "ripple", "Ripple"),
];

/// The Skin step. It changes no mesh: it describes the skin of each part, in place of the one the
/// part had.
pub(crate) struct SkinStep {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl SkinStep {
    pub(crate) fn new() -> SkinStep {
        SkinStep {
            schema: made::kind(SKIN, "Skin", defs()),
            inputs: [made::input("input", "Input", InputFrom::Step)],
        }
    }
}

impl StepType for SkinStep {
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

impl ShapeStep for SkinStep {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Size
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        let settings = skin_settings(call.settings);
        let at = choice(call.settings, "where", "both");
        let parts: Vec<&Body> = input
            .bodies
            .iter()
            .filter(|body| body.role == BodyRole::Part)
            .collect();
        let (middle, half_width_mm) = measures(&parts, call.size);

        let (mut painted, mut places) = (Vec::new(), Vec::new());
        if at == "painted" {
            let trees = parts
                .iter()
                .map(|body| call.surfaces.of(&body.mesh, call.context))
                .collect::<Result<Vec<_>, _>>()?;
            let surfaces: Vec<Surface<'_>> = parts
                .iter()
                .zip(&trees)
                .map(|(body, tree)| Surface {
                    mesh: &body.mesh,
                    tree,
                })
                .collect();
            let marks = paint_marks(call.settings);
            (painted, places) = find_on(&marks, &surfaces, call.size, call.context)?;
        }
        let mut painted = painted.into_iter();

        let mut bodies = Vec::with_capacity(input.bodies.len());
        for body in &input.bodies {
            let skin = match body.role {
                BodyRole::Part => Some(Arc::new(Skin {
                    settings: settings.clone(),
                    size: call.size,
                    middle,
                    half_width_mm,
                    faces: faces(&body.mesh, at, call.size, call.context)?,
                    paint: painted.next(),
                    calm: Vec::new(),
                })),
                BodyRole::Cavity | BodyRole::Infill => None,
                BodyRole::Support => body.skin.clone(),
            };
            bodies.push(Body {
                skin,
                ..body.clone()
            });
        }
        call.context.set_progress(1.0);
        let pattern = PATTERNS
            .iter()
            .find(|(pattern, ..)| *pattern == settings.pattern)
            .expect("every pattern has a name");
        let depth_mm = (f64::from(settings.depth_mm) * 100.0).round() / 100.0;
        Ok(StepOutput {
            bodies: Bodies {
                bodies,
                spare: Vec::new(),
                supports: input.supports.clone(),
                frame: input.frame,
            },
            facts: format!("{}, {depth_mm} mm deep", pattern.2),
            warnings: Vec::new(),
            places,
        })
    }
}

/// The faces of a part that may have a skin where the setting says `at`: none of the wall of a
/// hollow.
fn faces(mesh: &Mesh, at: &str, size: DVec3, task: &TaskContext) -> Result<FaceSet, Cancelled> {
    let holes = match at {
        "outside" | "holes" => Some(hole_faces(mesh, size, task)?),
        _ => None,
    };
    let wanted = |face: u32| {
        mesh.origin(face as usize) & INSIDE == 0
            && holes
                .as_ref()
                .is_none_or(|holes| holes.contains(face) == (at == "holes"))
    };
    Ok(FaceSet::of(
        (0..mesh.faces.len() as u32).filter(|&face| wanted(face)),
    ))
}

/// The middle of the box of `parts` at the size `size`, and half its longer side across the upright
/// axis, mm.
fn measures(parts: &[&Body], size: DVec3) -> (Vec3, f32) {
    let (low, high) = parts
        .iter()
        .flat_map(|body| &body.mesh.vertices)
        .map(|corner| corner.as_dvec3() * size)
        .fold(
            (DVec3::INFINITY, DVec3::NEG_INFINITY),
            |(low, high), corner| (low.min(corner), high.max(corner)),
        );
    let across = (high - low).truncate().max_element();
    (low.midpoint(high).as_vec3(), (across / 2.0) as f32)
}

/// The id of the choice `id`, or `start`.
fn choice<'a>(settings: &'a ParamValues, id: &str, start: &'a str) -> &'a str {
    match settings.get(&name(id)) {
        Some(Value::Choice(choice)) => choice,
        _ => start,
    }
}

/// What the skin looks like by the step's settings.
fn skin_settings(settings: &ParamValues) -> SkinSettings {
    let number = |id, start| made::number(settings, id, start) as f32;
    let whole = |id: &str, start: i64| match settings.get(&name(id)) {
        Some(Value::Int(value)) => *value,
        _ => start,
    };
    let chosen = choice(settings, "pattern", "classic");
    let pattern = PATTERNS
        .iter()
        .find(|(_, id, _)| *id == chosen)
        .map_or(Pattern::Classic, |found| found.0);
    SkinSettings {
        pattern,
        depth_mm: number("depth", DEPTH_MM),
        point_mm: number("point", 0.3),
        feature_mm: number("feature", 1.0),
        detail: whole("detail", 4) as u32,
        roughness: number("roughness", 0.5),
        wave_mm: number("wave", 2.0),
        shift: number("shift", 50.0) / 100.0,
        every_mm: number("every", 0.2),
        first_layer: settings.get(&name("first_layer")) == Some(&Value::Bool(true)),
        seed: whole("seed", 1).cast_unsigned(),
    }
}

/// The settings of the step's own.
fn defs() -> Vec<vulcan_graph::ParamDef> {
    let options = |options: &[(&str, &str)]| ParamType::Choice {
        options: options
            .iter()
            .map(|&(id, label)| ChoiceOption {
                id: id.to_owned(),
                label: label.to_owned(),
            })
            .collect(),
    };
    let number = |id: &str, label: &str, unit, [min, max]: [f64; 2], start: f64, help: &str| {
        let ty = ParamType::Number { unit, min, max };
        let start = Value::Number { value: start, unit };
        made::def(id, label, ty, start, help)
    };
    let length = |id: &str, label: &str, limits, start, help: &str| {
        number(id, label, Unit::Millimetre, limits, start, help)
    };
    let patterns = PATTERNS.map(|(_, id, label)| (id, label));
    let places = [
        ("outside", "Outside"),
        ("holes", "Holes"),
        ("both", "Outside and holes"),
        ("painted", "Painted area"),
    ];
    let whole = |id: &str, label: &str, [min, max]: [i64; 2], start: i64, help: &str| {
        let ty = ParamType::Int { min, max };
        made::def(id, label, ty, Value::Int(start), help)
    };
    vec![
        made::mark_def(),
        made::def(
            "pattern",
            "Pattern",
            options(&patterns),
            Value::Choice("classic".to_owned()),
            "What the skin looks like.",
        ),
        made::def(
            "where",
            "Where",
            options(&places),
            Value::Choice("both".to_owned()),
            "Which surfaces get the skin.",
        ),
        length(
            "depth",
            "Depth",
            [0.01, 2.0],
            DEPTH_MM,
            "How far the surface is pushed, inwards and outwards.",
        ),
        length(
            "point",
            "Point distance",
            [0.1, 5.0],
            0.3,
            "The distance between the points of the classic pattern.",
        ),
        length(
            "feature",
            "Feature size",
            [0.1, 50.0],
            1.0,
            "The size of the features of a noise or of cells.",
        ),
        whole(
            "detail",
            "Detail",
            [1, 8],
            4,
            "How many layers of noise are added up.",
        ),
        number(
            "roughness",
            "Roughness",
            Unit::Dimensionless,
            [0.0, 1.0],
            0.5,
            "How strong each further layer of noise is.",
        ),
        length(
            "wave",
            "Wavelength",
            [0.2, 50.0],
            2.0,
            "The length of a ripple's wave.",
        ),
        number(
            "shift",
            "Shift",
            Unit::Dimensionless,
            [0.0, 100.0],
            50.0,
            "How far a ripple's waves shift, in percent of a wave.",
        ),
        length(
            "every",
            "Every",
            [0.05, 10.0],
            0.2,
            "The height after which a ripple's waves shift.",
        ),
        made::def(
            "first_layer",
            "First layer",
            ParamType::Bool,
            Value::Bool(false),
            "Whether the first layer has a skin too.",
        ),
        whole(
            "seed",
            "Seed",
            [0, i64::MAX],
            1,
            "The number the random values come from.",
        ),
        paint_setting(),
    ]
}
