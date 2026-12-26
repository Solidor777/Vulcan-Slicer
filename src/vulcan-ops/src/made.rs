// SPDX-License-Identifier: AGPL-3.0-only
//! What the steps that change a shape share: their settings and messages, and the bodies they make
//! of the pieces of a changed model.

use std::borrow::Cow;
use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::INSIDE;
use vulcan_graph::built_in_name as name;
use vulcan_graph::step::{Carries, InputDef, InputFrom, StepError};
use vulcan_graph::{
    Bodies, Body, BodyRole, KindId, KindSchema, Message, ParamDef, ParamSchema, ParamType,
    ParamValues, Value,
};
use vulcan_shape::{FaceFrom, Piece, PieceKind, ShapeError};
use vulcan_task::TaskContext;

use crate::repair::repaired_copy;

#[cfg(test)]
pub(crate) mod tests;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 2] = [
    (REFUSED, "The shapes could not be combined: {why}"),
    (
        REPAIRED_COPY,
        "This model was not closed, so a repaired copy of it was used.",
    ),
];

/// The key of the message for shapes that the library that works on solids gives up on.
const REFUSED: &str = "ops.combine_refused";

/// The key of the warning of a step that worked on a repaired copy of its model.
pub(crate) const REPAIRED_COPY: &str = "ops.repaired_copy";

/// The bodies of `input` that make up the shape of the model, which are all but the supports, in
/// their order.
pub(crate) fn shape_bodies(input: &Bodies) -> impl Iterator<Item = &Body> {
    input
        .bodies
        .iter()
        .filter(|body| body.role != BodyRole::Support)
}

/// The bodies of `input` that a step which makes the shape anew passes on.
pub(crate) fn passed_on(input: &Bodies) -> impl Iterator<Item = Body> {
    input
        .bodies
        .iter()
        .filter(|body| body.role == BodyRole::Support)
        .cloned()
}

/// What `attempt` makes of `input`. Where it refuses a mesh as not closed, it is tried once more on
/// a copy of `input` whose parts are repaired with the starting settings of the Repair step, and
/// that copy is returned with the result: [`Cow::Owned`] says that it was used. Fails with
/// [`ShapeError::NotClosed`] where the repair fails or the copy is refused too.
pub(crate) fn or_repaired<'a, T>(
    input: &'a Bodies,
    task: &TaskContext,
    attempt: impl Fn(&Bodies) -> Result<T, ShapeError>,
) -> Result<(T, Cow<'a, Bodies>), ShapeError> {
    match attempt(input) {
        Ok(made) => Ok((made, Cow::Borrowed(input))),
        Err(ShapeError::NotClosed) => {
            let copy = repaired_copy(input, task)?;
            Ok((attempt(&copy)?, Cow::Owned(copy)))
        }
        Err(error) => Err(error),
    }
}

/// The bodies of `pieces`, whose meshes are in imported coordinates, placed by `frame`.
///
/// [`FaceFrom::solid`] is the index in `sources`, and [`FaceFrom::body`] counts the parts,
/// cavities and infill of that source in order. A face of the first source keeps its number, any
/// other gets `mark`. A part keeps the skin of the first body of the first source that has one and
/// gave it a face.
pub fn bodies(pieces: Vec<Piece>, sources: &[&Bodies], mark: u32, frame: DAffine3) -> Vec<Body> {
    let before: Vec<&Body> = sources
        .first()
        .map(|source| shape_bodies(source).collect())
        .unwrap_or_default();
    let kept = |from: &Option<FaceFrom>| from.filter(|from| from.solid == 0);
    pieces
        .into_iter()
        .map(|piece| {
            let origins = piece
                .from
                .iter()
                .map(|from| {
                    kept(from).map_or(mark, |from| {
                        before[from.body as usize].mesh.origin(from.face as usize)
                    })
                })
                .collect();
            let role = match piece.kind {
                PieceKind::Part => BodyRole::Part,
                PieceKind::Cavity => BodyRole::Cavity,
                PieceKind::Infill => BodyRole::Infill,
            };
            let skinned = before.iter().enumerate().find_map(|(index, body)| {
                let skin = body.skin.as_ref()?;
                let faces: Vec<Option<u32>> = piece
                    .from
                    .iter()
                    .map(|from| {
                        kept(from)
                            .filter(|from| from.body as usize == index)
                            .map(|from| from.face)
                    })
                    .collect();
                faces
                    .iter()
                    .any(Option::is_some)
                    .then(|| Arc::new(skin.carried(&faces)))
            });
            Body {
                mesh: Arc::new(piece.mesh.with_origins(origins)),
                placement: frame,
                role,
                skin: skinned.filter(|_| role == BodyRole::Part),
            }
        })
        .collect()
}

/// The number that the faces a step makes carry.
pub fn mark(settings: &ParamValues) -> u32 {
    match settings.get(&name("mark")) {
        Some(Value::Int(mark)) => u32::try_from(*mark).unwrap_or(0),
        _ => 0,
    }
}

/// A setting with a starting value.
pub(crate) fn def(id: &str, label: &str, ty: ParamType, start: Value, help: &str) -> ParamDef {
    ParamDef {
        name: name(id),
        label: label.to_owned(),
        ty,
        default: Some(start),
        help: help.to_owned(),
    }
}

/// The setting `mark`.
pub(crate) fn mark_def() -> ParamDef {
    // The top bit says that a face lies on the wall of a hollow.
    let numbers = ParamType::Int {
        min: 0,
        max: i64::from(INSIDE - 1),
    };
    def(
        "mark",
        "Mark",
        numbers,
        Value::Int(0),
        "The number the faces this step makes carry.",
    )
}

/// The record kind of a step.
pub(crate) fn kind(id: &str, label: &str, defs: Vec<ParamDef>) -> KindSchema {
    KindSchema {
        id: KindId::parse(id).expect("a built-in kind id is valid"),
        label: label.to_owned(),
        params: ParamSchema::new(defs).expect("a built-in schema is valid"),
    }
}

/// An input a step cannot run without.
pub(crate) fn input(id: &str, label: &str, from: InputFrom) -> InputDef {
    InputDef {
        name: name(id),
        label: label.to_owned(),
        needed: true,
        carries: Carries::Bodies,
        from,
    }
}

/// The number of a setting in its unit.
pub(crate) fn number(settings: &ParamValues, id: &str, start: f64) -> f64 {
    match settings.get(&name(id)) {
        Some(Value::Number { value, .. }) => *value,
        _ => start,
    }
}

/// The message with `key`.
pub(crate) fn message(key: &str) -> Message {
    Message::parse(key).expect("a built-in message key is valid")
}

/// Why a step has no result when its shape could not be changed; `not_closed` is the key of the
/// message for a mesh that does not close a volume.
pub(crate) fn failed(error: ShapeError, not_closed: &str) -> StepError {
    match error {
        ShapeError::Cancelled => StepError::Cancelled,
        ShapeError::NotClosed => StepError::Failed(message(not_closed)),
        ShapeError::Refused(why) => {
            StepError::Failed(message(REFUSED).with_arg(name("why"), Value::Text(why)))
        }
    }
}
