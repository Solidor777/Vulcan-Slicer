// SPDX-License-Identifier: AGPL-3.0-only
//! The two places of each attachment, looked for on the shapes of the models in the background.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::DVec3;
use vulcan_geom::anchor::{AnchorState, Surface, find, state};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::eval::{Evaluator, MeshSource, ShapeKey, visible};
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::{BodyRole, Document, KindId, ObjectId, Value, built_in_name as name};
use vulcan_io::MeshStore;
use vulcan_task::{Pool, Queue, Task, TaskContext, TaskEnd};

use crate::objects::is_attached;
use crate::slice::mesh_of;

#[cfg(test)]
mod tests;

/// What the look for the places of one attachment depends on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Asked {
    parent: ObjectId,
    /// The shapes of the model and of its parent.
    shapes: [ShapeKey; 2],
    /// The place on the model and the place on its parent.
    spots: [Spot; 2],
    /// The sizes of the two models, axis by axis.
    sizes: [DVec3; 2],
}

/// How the two places of an attachment fared.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Fared {
    /// The model it is attached to.
    pub(crate) parent: ObjectId,
    /// The place on the model, where it was found or where it was put.
    pub(crate) here: Spot,
    /// The worse of the two states.
    pub(crate) state: AnchorState,
}

struct Held {
    asked: Asked,
    task: Option<Task<Option<Fared>>>,
    fared: Option<Fared>,
}

/// The attachments of the visible models of the open project.
#[derive(Default)]
pub(crate) struct Attachments {
    held: BTreeMap<ObjectId, Held>,
    surfaces: Arc<SurfaceCache>,
}

impl Attachments {
    /// Forgets every attachment and stops the looks under way.
    pub(crate) fn clear(&mut self) {
        self.held.clear();
    }

    /// Takes in a changed document or new results of steps, and looks again for the places of the
    /// attachments of which a shape or a place is another.
    pub(crate) fn refresh(
        &mut self,
        document: &Document,
        evaluator: &Evaluator,
        pool: &Pool,
        meshes: &Arc<MeshStore>,
    ) {
        let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
        let mut before = std::mem::take(&mut self.held);
        for object in document.objects_of_kind(&kind) {
            let model = object.id();
            if !visible(document, model) || !is_attached(document, model) {
                continue;
            }
            let Some(asked) = asked(document, evaluator, model) else {
                continue;
            };
            let held = before.remove(&model);
            if let Some(held) = held.as_ref().filter(|held| held.asked == asked) {
                let held = Held {
                    asked,
                    task: None,
                    fared: held.fared,
                };
                self.held.insert(model, held);
                continue;
            }
            // While a shape is worked out, what was found stays.
            let shapes = [model, asked.parent].map(|model| shape(document, evaluator, model));
            let fared = held.as_ref().and_then(|held| held.fared);
            let [Some(own), Some(parent)] = shapes else {
                if let Some(held) = held {
                    self.held.insert(model, held);
                }
                continue;
            };
            let meshes = Arc::clone(meshes);
            let surfaces = Arc::clone(&self.surfaces);
            let task = pool.submit(Queue::Background, "engine.attached", move |task| {
                look(asked, [own, parent], &meshes, &surfaces, task)
            });
            let held = Held {
                asked,
                task: Some(task),
                fared,
            };
            self.held.insert(model, held);
        }
    }

    /// Takes in the looks that have ended. True when one found something else.
    pub(crate) fn poll(&mut self) -> bool {
        let mut changed = false;
        for held in self.held.values_mut() {
            let Some(end) = held.task.as_mut().and_then(Task::try_take) else {
                continue;
            };
            held.task = None;
            let fared = match end {
                TaskEnd::Done(fared) => fared,
                TaskEnd::Cancelled | TaskEnd::Panicked(_) => None,
            };
            changed |= held.fared != fared;
            held.fared = fared;
        }
        changed
    }

    /// Whether no look is under way.
    pub(crate) fn is_settled(&self) -> bool {
        self.held.values().all(|held| held.task.is_none())
    }

    /// Each attachment whose places have been looked for.
    pub(crate) fn fared(&self) -> impl Iterator<Item = (ObjectId, Fared)> {
        self.held
            .iter()
            .filter_map(|(&model, held)| Some((model, held.fared?)))
    }
}

fn spot(value: Option<&Value>) -> Option<Spot> {
    match value {
        Some(&Value::Spot { at, facing, origin }) => Some(Spot { at, facing, origin }),
        _ => None,
    }
}

/// What the attachment of `model` is looked for from; none while a model can have no result.
fn asked(document: &Document, evaluator: &Evaluator, model: ObjectId) -> Option<Asked> {
    let object = document.object(model)?;
    let &Value::Ref(Some(parent)) = object.value(&name("parent"))? else {
        return None;
    };
    let Value::Items(items) = object.value(&name("attach"))? else {
        return None;
    };
    let item = items.iter().find(|item| item.on)?;
    let size = |model| {
        let end = evaluator.frames().end(model).matrix3;
        DVec3::new(
            end.x_axis.length(),
            end.y_axis.length(),
            end.z_axis.length(),
        )
    };
    Some(Asked {
        parent,
        shapes: [evaluator.shape_key(model)?, evaluator.shape_key(parent)?],
        spots: [
            spot(item.values.get(&name("here")))?,
            spot(item.values.get(&name("there")))?,
        ],
        sizes: [size(model), size(parent)],
    })
}

/// The parts of the shape of `model`, without its supports; none while there is no result.
fn shape(document: &Document, evaluator: &Evaluator, model: ObjectId) -> Option<Vec<MeshSource>> {
    let end = scene::shape_end(document, model)?;
    let parts = evaluator.parts(model, Some(end)).ok()?;
    Some(
        parts
            .into_iter()
            .filter(|part| matches!(part.role, BodyRole::Part | BodyRole::Cavity))
            .map(|part| part.mesh)
            .collect(),
    )
}

/// Finds the two places of `asked` on the shapes of the model and its parent; none when a mesh
/// cannot be read or the look is stopped.
fn look(
    asked: Asked,
    shapes: [Vec<MeshSource>; 2],
    meshes: &MeshStore,
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Option<Fared> {
    let mut states = [AnchorState::Lost; 2];
    let mut here = asked.spots[0];
    for (side, sources) in shapes.iter().enumerate() {
        let bodies: Vec<Arc<Mesh>> = sources
            .iter()
            .map(|source| mesh_of(source, meshes).ok())
            .collect::<Option<_>>()?;
        let trees = bodies
            .iter()
            .map(|mesh| surfaces.of(mesh, task))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let on: Vec<Surface<'_>> = bodies
            .iter()
            .zip(&trees)
            .map(|(mesh, tree)| Surface { mesh, tree })
            .collect();
        let found = find(&on, &asked.spots[side], asked.sizes[side]);
        states[side] = state(found.as_ref());
        if side == 0 {
            here = found.map_or(here, |found| found.spot);
        }
    }
    let state = match states {
        [AnchorState::Lost, _] | [_, AnchorState::Lost] => AnchorState::Lost,
        [
            AnchorState::Moved { by_mm: a },
            AnchorState::Moved { by_mm: b },
        ] => AnchorState::Moved { by_mm: a.max(b) },
        [moved @ AnchorState::Moved { .. }, AnchorState::Held]
        | [AnchorState::Held, moved @ AnchorState::Moved { .. }] => moved,
        [AnchorState::Held, AnchorState::Held] => AnchorState::Held,
    };
    Some(Fared {
        parent: asked.parent,
        here,
        state,
    })
}
