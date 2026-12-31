// SPDX-License-Identifier: AGPL-3.0-only
//! What the view reads from the project: the models it draws, the plate, and where the handles
//! of the selected models and groups stand.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use glam::{DAffine3, DMat3, DVec3};
use vulcan_cmd::Session;
use vulcan_cmd::objects::{PlaceFrame, Record, common_centre, placed};
use vulcan_geom::{Box3, Mesh};
use vulcan_graph::eval::{Evaluator, MeshSource, visible};
use vulcan_graph::frames::{turn_angles, turn_matrix};
use vulcan_graph::{BodyRole, Document, Object, ObjectId, Supports, Value, scene};

use super::name;
use crate::lists::kind_is as is_kind;

/// The bodies of one model: each mesh and where it stands.
pub(super) type Parts = Vec<(Arc<Mesh>, DAffine3)>;

/// One visible model.
pub(super) struct Model {
    pub(super) id: ObjectId,
    pub(super) name: String,
    /// The parts of the model, then the meshes of its supports.
    pub(super) parts: Parts,
    /// `parts` as they are drawn: each with its skin once that is made.
    pub(super) look: Parts,
    /// For each of `parts`, its place among the bodies drawn of the model.
    pub(super) bodies: Vec<usize>,
    /// Whether the model shapes another one, and so is drawn half see-through.
    pub(super) faint: bool,
    /// How many of `parts` are parts of the model.
    pub(super) own: usize,
    /// The results of the template steps but the shown one, drawn faintly and nothing else.
    pub(super) templates: Parts,
    /// What the meshes of the supports are made from.
    pub(super) supports: Option<Supports>,
    /// The colour the model was given, as red, green and blue from 0 to 1; none while it
    /// has none of its own and so wears the theme's.
    pub(super) colour: Option<[f32; 3]>,
    /// Whether the parts are the result of the model as it is now.
    pub(super) current: bool,
    /// The model or a group around it is selected.
    pub(super) selected: bool,
}

impl Model {
    /// Draws each body with its mesh in `skins`, which are in the order the bodies are drawn in.
    pub(super) fn dress(&mut self, skins: &[Option<Arc<Mesh>>]) {
        for (part, &body) in self.look.iter_mut().zip(&self.bodies) {
            if let Some(Some(mesh)) = skins.get(body) {
                part.0 = Arc::clone(mesh);
            }
        }
    }
}

/// The boxes of meshes in their own coordinates, so that a mesh is read only once.
#[derive(Default)]
pub(super) struct Bounds {
    local: HashMap<usize, (Weak<Mesh>, Option<Box3>)>,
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

    /// The width, depth and height of `parts` along the axes of the first one's mesh, in
    /// millimetres.
    pub(super) fn size(&mut self, parts: &[(Arc<Mesh>, DAffine3)]) -> Option<DVec3> {
        let (_, first) = parts.first()?;
        let back = first.inverse();
        let local = parts
            .iter()
            .filter_map(|(mesh, placement)| Some(self.of(mesh)?.transformed(&(back * *placement))))
            .reduce(Box3::union)?;
        let axes = first.matrix3;
        let lengths = DVec3::new(
            axes.x_axis.length(),
            axes.y_axis.length(),
            axes.z_axis.length(),
        );
        Some(local.size() * lengths)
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
            // A failed step ends with an old result and nothing more to wait for.
            let current = evaluator.is_settled() || drawn.as_ref().is_some_and(|d| d.current);
            let supports = drawn.as_ref().and_then(|d| d.bodies.supports.clone());
            let mut bodies = drawn.map_or_else(Vec::new, |d| d.bodies.bodies.clone());
            let mut order: Vec<usize> = (0..bodies.len()).collect();
            order.sort_by_key(|&at| bodies[at].role == BodyRole::Support);
            bodies.sort_by_key(|body| body.role == BodyRole::Support);
            let own = bodies.partition_point(|body| body.role != BodyRole::Support);
            let parts: Parts = bodies
                .into_iter()
                .map(|body| (body.mesh, body.placement))
                .collect();
            Model {
                id: object.id(),
                name: text(object, "name").to_owned(),
                current,
                look: parts.clone(),
                bodies: order,
                faint: false,
                parts,
                own,
                templates: templates(session, evaluator, object.id()),
                supports,
                colour: Some(text(object, "colour"))
                    .filter(|own| !own.is_empty())
                    .map(vulcan_cmd::model_colour),
                selected: line(document, object.id()).any(|node| selection.contains(node.id())),
            }
        })
        .collect()
}

/// The parts of the results of the template steps of `model`, without the shown step, which is
/// drawn as the model itself.
fn templates(session: &Session, evaluator: &Evaluator, model: ObjectId) -> Parts {
    let marked = &session.view_state().templates;
    if marked.is_empty() {
        return Parts::new();
    }
    let chain = scene::steps_of(session.editor().document(), model);
    let shown = session.shown().get(&model).or(chain.last()).copied();
    chain
        .iter()
        .filter(|&&step| marked.contains(&step) && Some(step) != shown)
        .filter_map(|&step| evaluator.parts(model, Some(step)).ok())
        .flatten()
        .filter_map(|part| match part.mesh {
            MeshSource::Held(mesh) => Some((mesh, part.placement)),
            MeshSource::Stored(_) => None,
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
    world_box: impl Fn(ObjectId) -> Option<Box3>,
) -> Option<Target> {
    let nodes = selected_nodes(session);
    let document = session.editor().document();
    match nodes[..] {
        [] => None,
        [only] => visible(document, only)
            .then(|| single(session, evaluator, only))
            .flatten(),
        _ => {
            let centre = common_centre(document, &nodes, world_box)?;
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
        moved: now.start.matrix3 * now.moved,
        turn,
        scale: now.scale,
        linked,
    })
}
