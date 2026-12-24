// SPDX-License-Identifier: AGPL-3.0-only
//! Where every model and group stands: the matrices that take its own coordinates to the plate.

use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

use glam::{DAffine3, DMat3, DVec3, EulerRot};

use crate::scene::{self, GROUP, MODEL, param, target};
use crate::step::{StepTypes, Work};
use crate::{Document, Object, ObjectId, ParamValues, Value};

pub(crate) fn vector(values: &ParamValues, name: &str) -> DVec3 {
    match values.get(&param(name)) {
        Some(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
        _ => DVec3::ZERO,
    }
}

fn numbers(object: &Object, name: &str) -> Vec<f64> {
    match object.value(&param(name)) {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::Number { value, .. } => Some(*value),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The matrix stored by columns in the first 12 numbers, when there are that many.
fn matrix(numbers: &[f64]) -> Option<DAffine3> {
    let columns: &[f64; 12] = numbers.first_chunk()?;
    Some(DAffine3::from_cols_array(columns))
}

/// The turn of a matrix made of a turn and a scale along its own axes.
pub fn turn_of(linear: DMat3) -> DMat3 {
    DMat3::from_cols(
        linear.x_axis.normalize(),
        linear.y_axis.normalize(),
        linear.z_axis.normalize(),
    )
}

/// The turn by `angles`, in radians, about X, then Y, then Z.
pub fn turn_matrix(angles: DVec3) -> DMat3 {
    DMat3::from_euler(EulerRot::ZYX, angles.z, angles.y, angles.x)
}

/// Below this cosine of the angle about Y only the difference or the sum of the other two angles
/// is fixed by a turn.
const LOCKED_COSINE: f64 = 1e-6;

/// The angles about X, then Y, then Z, in radians, of the turn `matrix`: of all the triples that
/// give it, the one nearest `near`, so that a turn that goes on keeps counting in the same
/// direction. Source: the two Euler solutions of a rotation matrix (Slabaugh, "Computing Euler
/// angles from a rotation matrix"), each angle plus whole turns.
pub fn turn_angles(matrix: DMat3, near: DVec3) -> DVec3 {
    let (z, y, x) = matrix.to_euler(EulerRot::ZYX);
    let mut first = DVec3::new(x, y, z);
    if y.cos().abs() < LOCKED_COSINE {
        // About Y at +90 degrees the turn fixes X - Z, at -90 degrees X + Z; Z is taken from
        // `near`.
        first.x += y.signum() * (near.z - z);
        first.z = near.z;
    }
    let second = DVec3::new(first.x + PI, PI - first.y, first.z + PI);
    let wound = |angles: DVec3| angles + ((near - angles) / TAU).round() * TAU;
    let (first, second) = (wound(first), wound(second));
    if first.distance_squared(near) <= second.distance_squared(near) {
        first
    } else {
        second
    }
}

/// The plate-to-plate matrix of the settings `move`, `turn` (about X, then Y, then Z) and `pivot`
/// with the factors `scale`, for something that stands at `frame`. The pivot is given in the
/// coordinates `frame` starts from. The factors act along the axes of `frame`, so nothing skews.
pub fn placement(settings: &ParamValues, scale: DVec3, frame: DAffine3) -> DAffine3 {
    let turn = turn_matrix(vector(settings, "turn"));
    let own = turn_of(frame.matrix3);
    let linear = turn * own * DMat3::from_diagonal(scale) * own.transpose();
    let pivot = frame.transform_point3(vector(settings, "pivot"));
    let translation = pivot + vector(settings, "move") - linear * pivot;
    DAffine3::from_mat3_translation(linear, translation)
}

#[derive(Debug, Clone)]
struct NodeFrames {
    start: DAffine3,
    /// The frame before each step of a model.
    before: BTreeMap<ObjectId, DAffine3>,
    end: DAffine3,
    passed: DAffine3,
}

/// The frames of all models and groups of a document.
#[derive(Debug, Clone, Default)]
pub struct Frames {
    nodes: BTreeMap<ObjectId, NodeFrames>,
}

impl Frames {
    /// Works out the frames of `document`, whose parent links form no loop.
    pub fn of(document: &Document, types: &StepTypes) -> Frames {
        let mut frames = Frames::default();
        for object in document.objects() {
            let kind = object.kind().name().to_string();
            if kind == MODEL || kind == GROUP {
                frames.add(document, types, object.id());
            }
        }
        frames
    }

    fn add(&mut self, document: &Document, types: &StepTypes, id: ObjectId) -> DAffine3 {
        if let Some(node) = self.nodes.get(&id) {
            return node.passed;
        }
        let Some(object) = document.object(id) else {
            return DAffine3::IDENTITY;
        };
        let parent = target(document, id, &param("parent"));
        let base = parent.map_or(DAffine3::IDENTITY, |parent| {
            self.add(document, types, parent)
        });
        let start = base * matrix(&numbers(object, "offset")).unwrap_or(DAffine3::IDENTITY);
        let mut before = BTreeMap::new();
        let mut end = start;
        let passed = if object.kind().name().to_string() == GROUP {
            let scale = match object.value(&param("scale")) {
                Some(Value::Number { value, .. }) => *value,
                _ => 1.0,
            };
            end = placement(object.values(), DVec3::splat(scale), start) * start;
            end
        } else {
            for step in scene::steps_of(document, id) {
                before.insert(step, end);
                end = after_step(document, types, step, start, end);
            }
            // The turn of the end frame, placed so that the reference point of the first step, the
            // Import, lands where the whole end frame puts it.
            let import = scene::steps_of(document, id).first().copied();
            let anchor = import
                .and_then(|step| document.object(step))
                .map_or(DVec3::ZERO, |step| vector(step.values(), "reference_point"));
            let turn = turn_of(end.matrix3);
            let translation = end.transform_point3(anchor) - turn * anchor;
            DAffine3::from_mat3_translation(turn, translation)
        };
        self.nodes.insert(
            id,
            NodeFrames {
                start,
                before,
                end,
                passed,
            },
        );
        passed
    }

    /// What the parent of `node` passes on, times the offset.
    pub fn start(&self, node: ObjectId) -> DAffine3 {
        self.nodes[&node].start
    }

    /// The frame of `model` as `step`, one of its steps, receives it.
    pub fn before(&self, model: ObjectId, step: ObjectId) -> DAffine3 {
        self.nodes[&model].before[&step]
    }

    /// The frame after the last step of `model`.
    pub fn end(&self, model: ObjectId) -> DAffine3 {
        self.nodes[&model].end
    }

    /// What `node` passes on to what is attached to it: a group its whole frame, a model a rigid
    /// placement with the turn of its end frame that puts its reference point where the end frame
    /// does.
    pub fn passed(&self, node: ObjectId) -> DAffine3 {
        self.nodes[&node].passed
    }
}

/// The frame after one step of a model that starts at `start` and has reached `frame`.
fn after_step(
    document: &Document,
    types: &StepTypes,
    step: ObjectId,
    start: DAffine3,
    frame: DAffine3,
) -> DAffine3 {
    let Some(object) = document.object(step) else {
        return frame;
    };
    let Some(step_type) = types.get(object.kind()) else {
        return frame;
    };
    if object.value(&param("on")) == Some(&Value::Bool(false)) {
        return frame;
    }
    if object.value(&param("frozen")) == Some(&Value::Bool(true))
        && let Some(kept) = matrix(&numbers(object, "kept_frames"))
    {
        return start * kept;
    }
    match step_type.work() {
        Work::Placement(placing) => placing.matrix(object.values(), frame) * frame,
        Work::Shape(_) | Work::OnCommand => frame,
    }
}
