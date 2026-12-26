// SPDX-License-Identifier: AGPL-3.0-only
//! The meshes with their skin that the 3D view draws, each made once in the background.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_geom::Mesh;
use vulcan_geom::skin::{Skin, skinned};
use vulcan_graph::eval::{Evaluator, visible};
use vulcan_graph::{Body, BodyRole, Document, ObjectId};
use vulcan_task::{Queue, TaskEnd};

use crate::engine::Engine;
use crate::ghosts::Latest;
use crate::plate::layer_mm;
use crate::slice::smooth_below_mm;

#[cfg(test)]
mod tests;

/// The most faces of a mesh that is drawn with its skin.
const MOST_FACES: usize = 2_000_000;

/// How finely the shape matrix is told apart: what lies closer is the rounding of one placement.
const STEPS_PER_UNIT: f64 = 1e6;

/// What a mesh with its skin is made from.
#[derive(Clone)]
struct Key {
    mesh: Arc<Mesh>,
    skin: Arc<Skin>,
    /// The body's placement without its sideways position, which changes nothing of the skin.
    shape: DAffine3,
    smooth_below_mm: f32,
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        let rounded = |shape: &DAffine3| {
            shape
                .to_cols_array()
                .map(|value| (value * STEPS_PER_UNIT).round())
        };
        Arc::ptr_eq(&self.mesh, &other.mesh)
            && self.smooth_below_mm == other.smooth_below_mm
            && rounded(&self.shape) == rounded(&other.shape)
            && self.skin == other.skin
    }
}

impl Key {
    /// What the skin of `body` is made from where layers are `layer_mm` high; none for supports
    /// and a body without a skin.
    fn of(body: &Body, layer_mm: f64) -> Option<Key> {
        let skin = body
            .skin
            .as_ref()
            .filter(|_| body.role != BodyRole::Support)?;
        let mut shape = body.placement;
        shape.translation *= DVec3::Z;
        Some(Key {
            mesh: Arc::clone(&body.mesh),
            skin: Arc::clone(skin),
            shape,
            smooth_below_mm: smooth_below_mm(skin, layer_mm),
        })
    }
}

/// What the work for one mesh gives: nothing where it was stopped.
type Made = Option<(Key, Arc<Mesh>)>;

/// The meshes with their skin of the models of the open project.
#[derive(Default)]
pub(crate) struct Skins {
    made: Vec<(Key, Arc<Mesh>)>,
    /// The mesh being made for each model, and the one that waits.
    work: BTreeMap<ObjectId, Work>,
}

/// The work for one model.
#[derive(Default)]
struct Work {
    /// What the run under way makes its mesh from.
    making: Option<Key>,
    latest: Latest<Key, Made>,
}

impl Skins {
    fn made(&self, key: &Key) -> Option<&Arc<Mesh>> {
        let (_, mesh) = self.made.iter().find(|(made, _)| made == key)?;
        Some(mesh)
    }

    /// Forgets the meshes that no model shows.
    pub(crate) fn forget(&mut self, document: &Document, evaluator: &Evaluator) {
        if self.made.is_empty() && self.work.is_empty() {
            return;
        }
        let mut shown = Vec::new();
        self.work
            .retain(|&model, _| document.object(model).is_some());
        for object in document.objects() {
            let model = object.id();
            if !visible(document, model) {
                self.work.remove(&model);
                continue;
            }
            let Some(drawn) = evaluator.drawn(model) else {
                continue;
            };
            let layer_mm = layer_mm(document, model);
            let bodies = drawn.bodies.bodies.iter();
            shown.extend(bodies.filter_map(|body| Key::of(body, layer_mm)));
        }
        self.made.retain(|(key, _)| shown.contains(key));
    }
}

impl Engine {
    /// For each body drawn of `model`, in the order of [`Evaluator::drawn`], its mesh with the
    /// skin; none while it is made, and for a body without a skin.
    pub fn skinned(&mut self, model: ObjectId) -> Vec<Option<Arc<Mesh>>> {
        let (meshes, wanted) = self.looked_up(model);
        if wanted.is_some() {
            self.skins.work.entry(model).or_default().latest.ask(wanted);
            self.start_skin(model);
        }
        meshes
    }

    /// What [`skinned`](Engine::skinned) gives, without asking for what is not made yet.
    pub fn made_skins(&self, model: ObjectId) -> Vec<Option<Arc<Mesh>>> {
        self.looked_up(model).0
    }

    /// The meshes made for the bodies of `model`, and what the first body still lacks one from.
    fn looked_up(&self, model: ObjectId) -> (Vec<Option<Arc<Mesh>>>, Option<Key>) {
        let Some(drawn) = self.evaluator().drawn(model) else {
            return (Vec::new(), None);
        };
        let layer_mm = layer_mm(self.session().editor().document(), model);
        let mut wanted = None;
        let meshes = drawn
            .bodies
            .bodies
            .iter()
            .map(|body| {
                let key = Key::of(body, layer_mm)?;
                let made = self.skins.made(&key).cloned();
                if made.is_none() {
                    wanted.get_or_insert(key);
                }
                made
            })
            .collect();
        (meshes, wanted)
    }

    /// Takes in the meshes that are ready and starts the next. True when there is a new one.
    pub(crate) fn poll_skins(&mut self) -> bool {
        let ended: Vec<_> = self
            .skins
            .work
            .iter_mut()
            .filter_map(|(&model, work)| {
                let end = work.latest.ended()?;
                work.making = None;
                Some((model, end))
            })
            .collect();
        let mut changed = false;
        for (model, end) in ended {
            if let TaskEnd::Done(Some(made)) = end {
                self.skins.made.push(made);
                changed = true;
            }
            self.start_skin(model);
        }
        if changed {
            let document = self.session.editor().document();
            self.skins.forget(document, &self.evaluator);
        }
        changed
    }

    /// Whether no mesh with a skin is being made.
    pub(crate) fn skins_are_settled(&self) -> bool {
        self.skins.work.values().all(|work| work.latest.is_idle())
    }

    /// Starts on the mesh that waits for `model`, when none is being made for it.
    fn start_skin(&mut self, model: ObjectId) {
        let Some(key) = self
            .skins
            .work
            .get_mut(&model)
            .and_then(|work| work.latest.due())
        else {
            return;
        };
        // It may have been made while it waited, or be under way for a linked copy.
        let mut others = self.skins.work.values();
        if self.skins.made(&key).is_some() || others.any(|work| work.making.as_ref() == Some(&key))
        {
            return;
        }
        let making = key.clone();
        let task = self
            .pool
            .submit(Queue::Background, "engine.skinned", move |task| {
                let (mesh, _) = skinned(
                    &key.mesh,
                    &key.skin,
                    key.shape,
                    key.smooth_below_mm,
                    MOST_FACES,
                    task,
                )
                .ok()?;
                Some((key, Arc::new(mesh)))
            });
        if let Some(work) = self.skins.work.get_mut(&model) {
            work.making = Some(making);
            work.latest.run(task);
        }
    }
}
