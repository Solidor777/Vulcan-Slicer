// SPDX-License-Identifier: AGPL-3.0-only
//! What the view reads from the project: the models it draws, the plate, and where the handles
//! of the selected models and groups stand.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DAffine3, DMat3, DVec3};
use vulcan_cmd::Session;
use vulcan_cmd::objects::{PlaceFrame, Record, placed};
use vulcan_geom::{Box3, Mesh};
use vulcan_graph::eval::Evaluator;
use vulcan_graph::frames::turn_of;
use vulcan_graph::{Document, Object, ObjectId, Value, scene};

use super::name;
use crate::lists::kind_is as is_kind;

/// The colour of a model that has none.
const DEFAULT_COLOUR: [f32; 3] = [0.62, 0.66, 0.72];

/// The bodies of one model: each mesh and where it stands.
pub(super) type Parts = Vec<(Arc<Mesh>, DAffine3)>;

/// One visible model.
pub(super) struct Model {
    pub(super) id: ObjectId,
    pub(super) name: String,
    pub(super) parts: Parts,
    pub(super) colour: [f32; 3],
    /// Whether the parts are the result of the model as it is now.
    pub(super) current: bool,
    /// The model or a group around it is selected.
    pub(super) selected: bool,
}

/// The boxes of meshes in their own coordinates, so each mesh is read once.
#[derive(Default)]
pub(super) struct Bounds(HashMap<usize, (std::sync::Weak<Mesh>, Option<Box3>)>);

impl Bounds {
    fn of(&mut self, mesh: &Arc<Mesh>) -> Option<Box3> {
        let key = Arc::as_ptr(mesh).addr();
        self.0.retain(|_, (held, _)| held.strong_count() > 0);
        self.0
            .entry(key)
            .or_insert_with(|| (Arc::downgrade(mesh), mesh.bounds()))
            .1
    }

    /// The box around `parts` as they stand.
    pub(super) fn around(&mut self, parts: &Parts) -> Option<Box3> {
        parts
            .iter()
            .filter_map(|(mesh, placement)| Some(self.of(mesh)?.transformed(placement)))
            .reduce(Box3::union)
    }
}

fn flag(object: &Object, setting: &str) -> Option<bool> {
    match object.value(&name(setting)) {
        Some(Value::Bool(value)) => Some(*value),
        _ => None,
    }
}

pub(super) fn text<'a>(object: &'a Object, setting: &str) -> &'a str {
    match object.value(&name(setting)) {
        Some(Value::Text(value)) => value,
        _ => "",
    }
}

fn vector(object: &Object, setting: &str) -> DVec3 {
    match object.value(&name(setting)) {
        Some(Value::Point3(value) | Value::Rotation(value)) => *value,
        _ => DVec3::ZERO,
    }
}

/// The colour written as `#rrggbb`.
fn colour_of(text: &str) -> Option<[f32; 3]> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some([r, g, b].map(|byte| f32::from(byte) / 255.0))
}

/// The object and the groups and models it moves with, itself first.
fn line(document: &Document, id: ObjectId) -> impl Iterator<Item = &Object> {
    std::iter::successors(document.object(id), |object| {
        match object.value(&name("parent")) {
            Some(Value::Ref(Some(parent))) => document.object(*parent),
            _ => None,
        }
    })
}

/// Whether neither `id` nor a group around it is hidden.
fn visible(document: &Document, id: ObjectId) -> bool {
    line(document, id).all(|node| flag(node, "visible") != Some(false))
}

/// Every visible model with the last good result of its shown step.
pub(super) fn models(session: &Session, evaluator: &Evaluator) -> Vec<Model> {
    let document = session.editor().document();
    let selection = session.selection();
    let objects = document
        .objects()
        .filter(|object| is_kind(object, scene::MODEL));
    objects
        .filter(|object| visible(document, object.id()))
        .map(|object| {
            let drawn = evaluator.drawn(object.id());
            Model {
                id: object.id(),
                name: text(object, "name").to_owned(),
                // A failed step ends with an old result and nothing more to wait for.
                current: evaluator.is_settled() || drawn.as_ref().is_some_and(|d| d.current),
                parts: drawn.map_or_else(Vec::new, |drawn| {
                    let bodies = drawn.bodies.bodies.iter();
                    bodies
                        .map(|body| (Arc::clone(&body.mesh), body.placement))
                        .collect()
                }),
                colour: colour_of(text(object, "colour")).unwrap_or(DEFAULT_COLOUR),
                selected: line(document, object.id()).any(|node| selection.contains(node.id())),
            }
        })
        .collect()
}

/// The size of the first plate: width, depth and height in millimetres.
pub(super) fn plate_size(document: &Document) -> DVec3 {
    let plate = document
        .objects()
        .find(|object| is_kind(object, scene::PLATE));
    plate.map_or(DVec3::ZERO, |plate| vector(plate, "size"))
}

/// The selected models and groups, without those that move with another of them.
pub(super) fn selected_nodes(session: &Session) -> Vec<ObjectId> {
    let document = session.editor().document();
    let selection = session.selection();
    let is_node = |object: &Object| is_kind(object, scene::MODEL) || is_kind(object, scene::GROUP);
    selection
        .ids()
        .iter()
        .copied()
        .filter(|&id| document.object(id).is_some_and(is_node))
        .filter(|&id| {
            !line(document, id)
                .skip(1)
                .any(|parent| selection.contains(parent.id()))
        })
        .collect()
}

/// The placement settings the handles and the number bar work on.
pub(super) struct Target {
    pub(super) nodes: Vec<ObjectId>,
    /// Where the handles stand, in world millimetres.
    pub(super) centre: DVec3,
    /// The model's own axes, along which it scales.
    pub(super) axes: DMat3,
    /// The move, in millimetres; zero for several objects.
    pub(super) moved: DVec3,
    /// The turn about X, Y and Z, in radians; zero for several objects.
    pub(super) turn: DVec3,
    /// The factors; one for several objects.
    pub(super) scale: DVec3,
    /// Whether one factor changes all three.
    pub(super) linked: bool,
}

/// What a command on the selection changes, or `None` when nothing selected shows.
pub(super) fn target(
    session: &Session,
    evaluator: &Evaluator,
    models: &[Model],
    bounds: &mut Bounds,
) -> Option<Target> {
    let nodes = selected_nodes(session);
    let document = session.editor().document();
    match nodes[..] {
        [] => None,
        [only] => visible(document, only)
            .then(|| single(session, evaluator, only))
            .flatten(),
        _ => {
            let around = models
                .iter()
                .filter(|model| line(document, model.id).any(|node| nodes.contains(&node.id())))
                .filter_map(|model| bounds.around(&model.parts))
                .reduce(Box3::union)?;
            Some(Target {
                centre: around.centre(),
                axes: DMat3::IDENTITY,
                moved: DVec3::ZERO,
                turn: DVec3::ZERO,
                scale: DVec3::ONE,
                // A group takes one factor only.
                linked: true,
                nodes,
            })
        }
    }
}

fn single(session: &Session, evaluator: &Evaluator, node: ObjectId) -> Option<Target> {
    let document = session.editor().document();
    let frames = evaluator.frames();
    let is_group = is_kind(document.object(node)?, scene::GROUP);
    let now = placed(session, node, |frame| match frame {
        PlaceFrame::Start(node) => frames.start(node),
        PlaceFrame::Before(model, step) => frames.before(model, step),
        PlaceFrame::End(model) => frames.end(model),
    });
    let at = now.at + now.moved;
    let (centre, drawn) = if is_group {
        (at, frames.passed(node))
    } else {
        let steps = scene::steps_of(document, node);
        // The frame of the model's shape once the step at `step`, or none, has run.
        let after = |step: Option<ObjectId>| {
            let next = step
                .and_then(|step| steps.iter().position(|&known| known == step))
                .map_or(0, |index| index + 1);
            steps
                .get(next)
                .map_or_else(|| frames.end(node), |&next| frames.before(node, next))
        };
        let edited = match now.record {
            Record::Existing(step) => Some(step),
            Record::New { after, .. } => after,
        };
        // The model is drawn as its shown step leaves it, else as its last one does; the steps
        // in between carry the edited step's pivot along.
        let drawn = match session.shown().get(&node) {
            Some(&shown) => after(Some(shown)),
            None => frames.end(node),
        };
        let carried = drawn * after(edited).inverse();
        (carried.transform_point3(at), drawn)
    };
    let linked = match now.record {
        Record::Existing(id) => flag(document.object(id)?, "scale_linked") != Some(false),
        Record::New { .. } => true,
    };
    Some(Target {
        nodes: vec![node],
        centre,
        axes: turn_of(drawn.matrix3),
        moved: now.moved,
        turn: now.turn,
        scale: now.scale,
        linked,
    })
}
