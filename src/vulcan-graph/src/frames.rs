// SPDX-License-Identifier: AGPL-3.0-only
//! Where every model and group stands: the matrices that take its own coordinates to the plate.

use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

use glam::{DAffine3, DMat3, DVec3, EulerRot};

use vulcan_geom::Spot;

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

/// Plate millimetres per unit of each axis of a matrix made of a turn and a scale along its own
/// axes.
pub fn size_of(linear: DMat3) -> DVec3 {
    DVec3::new(
        linear.x_axis.length(),
        linear.y_axis.length(),
        linear.z_axis.length(),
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
    /// The end frame without what attachments raise it by.
    level: DAffine3,
    /// How far, mm, the model is drawn above `level`: the lift of the model it hangs on by
    /// attachment, through all in between; its own lift when it is not attached.
    raise_mm: f64,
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
        let held = attachment(document, object)
            .zip(parent)
            .map(|(held, parent)| {
                let parent = &self.nodes[&parent];
                held.start(document, types, id, parent.level, parent.raise_mm)
            });
        let offset = || base * matrix(&numbers(object, "offset")).unwrap_or(DAffine3::IDENTITY);
        let start = held.map_or_else(offset, |held| held.start);
        let mut before = BTreeMap::new();
        let mut end = start;
        let is_group = object.kind().name().to_string() == GROUP;
        let passed = if is_group {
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
        let lift_mm = if is_group {
            0.0
        } else {
            scene::lift_mm(document, id)
        };
        let raise_mm = held.map_or(lift_mm, |held| held.raise_mm);
        let above_level = held.map_or(0.0, |held| held.raise_mm - lift_mm);
        let level = DAffine3::from_translation(DVec3::Z * -above_level) * end;
        self.nodes.insert(
            id,
            NodeFrames {
                start,
                before,
                end,
                level,
                raise_mm,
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

    /// The end frame of `model` without what attachments raise it by. Booleans compare models by
    /// it, so that supports do not move one model's shape against another's.
    pub fn level(&self, model: ObjectId) -> DAffine3 {
        self.nodes[&model].level
    }

    /// What `node` passes on to what is attached to it: a group its whole frame, a model a rigid
    /// placement with the turn of its end frame that puts its reference point where the end frame
    /// does.
    pub fn passed(&self, node: ObjectId) -> DAffine3 {
        self.nodes[&node].passed
    }
}

/// Where a model is held on its parent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attachment {
    /// The place on the model.
    pub here: Spot,
    /// The place on the parent.
    pub there: Spot,
    /// The turn about the line through the two places, radians.
    pub turn: f64,
    /// The gap between the two places, mm.
    pub distance_mm: f64,
}

/// How an attached model starts, and how far its parent raises it.
#[derive(Clone, Copy)]
struct Held {
    start: DAffine3,
    raise_mm: f64,
}

impl Attachment {
    /// How `model` starts on a parent whose end frame without its raise is `parent_level` and
    /// which is drawn `raise_mm` above that.
    fn start(
        &self,
        document: &Document,
        types: &StepTypes,
        model: ObjectId,
        parent_level: DAffine3,
        raise_mm: f64,
    ) -> Held {
        let own = end_from(document, types, model, DAffine3::IDENTITY).matrix3;
        let size = size_of(own);
        let level = attached_end(
            parent_level,
            &self.there,
            &self.here,
            size,
            self.turn,
            self.distance_mm,
        );
        // The model's own Supports step adds its lift to the end frame again.
        let above_level = raise_mm - scene::lift_mm(document, model);
        let end = DAffine3::from_translation(DVec3::Z * above_level) * level;
        Held {
            start: start_for_end(document, types, model, end),
            raise_mm,
        }
    }
}

/// The attachment of `object`, when it has one that is on and its parent is a model.
pub fn attachment(document: &Document, object: &Object) -> Option<Attachment> {
    let parent = target(document, object.id(), &param("parent"))?;
    if document.object(parent)?.kind().name().to_string() != MODEL {
        return None;
    }
    let Some(Value::Items(items)) = object.value(&param("attach")) else {
        return None;
    };
    let item = items.iter().find(|item| item.on)?;
    let spot = |name: &str| item.values.get(&param(name))?.as_spot();
    let number = |name: &str| match item.values.get(&param(name)) {
        Some(Value::Number { value, .. }) => *value,
        _ => 0.0,
    };
    Some(Attachment {
        here: spot("here")?,
        there: spot("there")?,
        turn: number("turn"),
        distance_mm: number("distance"),
    })
}

/// A direction of length 1 across `facing`, fixed by it: the part of +Z across it, or of +X where
/// `facing` is near the vertical.
fn across(facing: DVec3) -> DVec3 {
    let toward = if facing.z.abs() < 0.9 {
        DVec3::Z
    } else {
        DVec3::X
    };
    (toward - facing * facing.dot(toward)).normalize()
}

/// The end frame of a model of the size `size`, its factors along its own axes, whose place
/// `here` lies on the place `there` of a parent with the end frame `parent_end`: `distance_mm` away
/// along the parent's direction there, the two directions opposed, and turned by `turn`, in
/// radians, about that direction. The turn counts from directions fixed in each model's own
/// coordinates, so the child turns with its parent.
pub fn attached_end(
    parent_end: DAffine3,
    there: &Spot,
    here: &Spot,
    size: DVec3,
    turn: f64,
    distance_mm: f64,
) -> DAffine3 {
    // A direction of a surface goes by the inverse transpose, a direction along it by the matrix,
    // so the two stay square to each other.
    let normal = |linear: DMat3, facing: DVec3| (linear.inverse().transpose() * facing).normalize();
    let frame = |along: DVec3, facing: DVec3| DMat3::from_cols(along, facing.cross(along), facing);
    let scale = DMat3::from_diagonal(size);
    let child = frame(
        (scale * across(here.facing)).normalize(),
        normal(scale, here.facing),
    );
    let out = normal(parent_end.matrix3, there.facing);
    let along = (parent_end.matrix3 * across(there.facing)).normalize();
    let wanted = frame(DMat3::from_axis_angle(out, turn) * along, -out);
    let linear = wanted * child.transpose() * scale;
    let place = parent_end.transform_point3(there.at) + out * distance_mm;
    DAffine3::from_mat3_translation(linear, place - linear * here.at)
}

/// The start from which the steps of `model` end with the turn and the place of `end`. Placements
/// turn from the left, and a frozen step replaces what came before it.
pub fn start_for_end(
    document: &Document,
    types: &StepTypes,
    model: ObjectId,
    end: DAffine3,
) -> DAffine3 {
    // The turns of the steps after the last frozen one, and the turn that one keeps.
    let (mut later, mut kept) = (DMat3::IDENTITY, DMat3::IDENTITY);
    let mut frame = DAffine3::IDENTITY;
    for step in scene::steps_of(document, model) {
        let next = after_step(document, types, step, DAffine3::IDENTITY, frame);
        if frozen_frame(document, step).is_some() {
            (later, kept) = (DMat3::IDENTITY, turn_of(next.matrix3));
        } else {
            later = turn_of(next.matrix3) * turn_of(frame.matrix3).transpose() * later;
        }
        frame = next;
    }
    let turn = later.transpose() * turn_of(end.matrix3) * kept.transpose();
    // Moving the start moves the end alike.
    let turned = DAffine3::from_mat3(turn);
    let reached = end_from(document, types, model, turned);
    DAffine3::from_mat3_translation(turn, end.translation - reached.translation)
}

/// The frame after the last step of `model` when it starts at `start`.
fn end_from(document: &Document, types: &StepTypes, model: ObjectId, start: DAffine3) -> DAffine3 {
    scene::steps_of(document, model)
        .into_iter()
        .fold(start, |frame, step| {
            after_step(document, types, step, start, frame)
        })
}

/// The frame that `step` keeps from its start, when it is on and frozen.
fn frozen_frame(document: &Document, step: ObjectId) -> Option<DAffine3> {
    let object = document.object(step)?;
    let is = |name: &str, value: bool| object.value(&param(name)) == Some(&Value::Bool(value));
    if is("on", false) || !is("frozen", true) {
        return None;
    }
    matrix(&numbers(object, "kept_frames"))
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
    if let Some(kept) = frozen_frame(document, step) {
        return start * kept;
    }
    match step_type.work() {
        Work::Placement(placing) => placing.matrix(object.values(), frame) * frame,
        Work::Shape(_) | Work::OnCommand => frame,
    }
}
