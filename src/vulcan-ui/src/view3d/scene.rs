// SPDX-License-Identifier: AGPL-3.0-only
//! What the view reads from the project: the models it draws, the plate, and where the handles
//! of the selected models and groups stand.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use glam::{DAffine3, DMat3, DVec3};
use vulcan_cmd::Session;
use vulcan_cmd::objects::{PlaceFrame, Record, common_centre, placed};
use vulcan_geom::{Box3, Mesh, placed_bounds};
use vulcan_graph::eval::{Evaluator, visible};
use vulcan_graph::frames::{turn_angles, turn_matrix};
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

/// A mesh, where it stood, and the exact box of it there.
type PlacedBox = (Weak<Mesh>, DAffine3, Option<Box3>);

/// The boxes of meshes, so that a mesh is read only when a box of it is new.
#[derive(Default)]
pub(super) struct Bounds {
    /// In the mesh's own coordinates.
    local: HashMap<usize, (Weak<Mesh>, Option<Box3>)>,
    /// The exact box of a mesh of a model, where it stood last.
    placed: HashMap<(ObjectId, usize), PlacedBox>,
}

impl Bounds {
    fn of(&mut self, mesh: &Arc<Mesh>) -> Option<Box3> {
        let key = Arc::as_ptr(mesh).addr();
        self.local.retain(|_, (held, _)| held.strong_count() > 0);
        self.local
            .entry(key)
            .or_insert_with(|| (Arc::downgrade(mesh), mesh.bounds()))
            .1
    }

    /// The exact box around the corners of `parts` of `model` as they stand.
    fn exact(&mut self, model: ObjectId, parts: &Parts) -> Option<Box3> {
        self.placed.retain(|_, (held, ..)| held.strong_count() > 0);
        parts
            .iter()
            .filter_map(|(mesh, placement)| {
                let new = || {
                    let held = Arc::downgrade(mesh);
                    (held, *placement, placed_bounds(mesh, placement))
                };
                let key = (model, Arc::as_ptr(mesh).addr());
                let known = self.placed.entry(key).or_insert_with(new);
                if known.1.matrix3 != placement.matrix3 {
                    *known = new();
                }
                // A move alone shifts the box, so dragging a large model does not read it anew.
                let shift = DAffine3::from_translation(placement.translation - known.1.translation);
                known.2.map(|around| around.transformed(&shift))
            })
            .reduce(Box3::union)
    }

    /// A box around `parts` as they stand, which may be larger than them when they are turned.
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
            let centre = common_centre(document, &nodes, |id| {
                let model = models.iter().find(|model| model.id == id)?;
                bounds.exact(id, &model.parts)
            })?;
            Some(Target {
                centre,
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
    let now = placed(session, node, |frame| match frame {
        PlaceFrame::Start(node) => frames.start(node),
        PlaceFrame::Before(model, step) => frames.before(model, step),
        PlaceFrame::End(model) => frames.end(model),
        PlaceFrame::Passed(node) => frames.passed(node),
    });
    let linked = match now.record {
        Record::Existing(id) => flag(document.object(id)?, "scale_linked") != Some(false),
        Record::New { .. } => true,
    };
    // The angles are about the axes on screen, as the numbers are read there. Where later steps
    // turn those axes, the step's own angles say nothing about them, so the smallest are shown.
    let near = if now.seen.abs_diff_eq(DMat3::IDENTITY, 1e-9) {
        now.turn
    } else {
        DVec3::ZERO
    };
    let turn = turn_angles(
        now.seen * turn_matrix(now.turn) * now.seen.transpose(),
        near,
    );
    Some(Target {
        nodes: vec![node],
        centre: now.carried.transform_point3(now.at + now.moved),
        axes: now.axes,
        moved: now.moved,
        turn,
        scale: now.scale,
        linked,
    })
}
