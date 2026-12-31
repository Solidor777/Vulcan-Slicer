// SPDX-License-Identifier: AGPL-3.0-only
//! What the pointer shows before a click: the drain hole it would drill and the place an attached
//! model would go to. Also the models that shape another one, which are drawn as ghosts.

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::eval::MeshSource;
use vulcan_graph::frames::{attached_end, size_of};
use vulcan_graph::scene::{self, HOLES};
use vulcan_graph::{Bodies, Body, BodyRole, ObjectId};
use vulcan_io::MeshStore;
use vulcan_ops::HoleWalls;
use vulcan_shape::ShapeError;
use vulcan_shape::holes::Hole;
use vulcan_task::{Cancelled, Queue, Task, TaskContext, TaskEnd};

use crate::engine::Engine;
use crate::objects::least_turn;
use crate::shape::step_after_hollow;
use crate::slice::mesh_of;

#[cfg(test)]
mod tests;

/// Work of which one run is under way at a time. What is asked meanwhile waits, and only the
/// newest of it.
pub(crate) struct Latest<A, T> {
    next: Option<A>,
    running: Option<Task<T>>,
}

impl<A, T> Default for Latest<A, T> {
    fn default() -> Latest<A, T> {
        Latest {
            next: None,
            running: None,
        }
    }
}

impl<A, T: Send + 'static> Latest<A, T> {
    /// Has `ask` wait in place of what waited.
    pub(crate) fn ask(&mut self, ask: Option<A>) {
        self.next = ask;
    }

    /// Takes the ask that waits, when no run is under way.
    pub(crate) fn due(&mut self) -> Option<A> {
        if self.running.is_some() {
            return None;
        }
        self.next.take()
    }

    /// Takes in the run started for the ask that was due.
    pub(crate) fn run(&mut self, task: Task<T>) {
        self.running = Some(task);
    }

    /// How the run under way ended, once it has.
    pub(crate) fn ended(&mut self) -> Option<TaskEnd<T>> {
        let end = self.running.as_mut()?.try_take()?;
        self.running = None;
        Some(end)
    }

    /// Whether no run is under way and nothing waits.
    pub(crate) fn is_idle(&self) -> bool {
        self.running.is_none() && self.next.is_none()
    }
}

/// A drain hole the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoleAsk {
    /// The middle of its mouth, on the surface of the model, in imported coordinates.
    pub spot: Spot,
    /// How wide it is, mm.
    pub width_mm: f64,
    /// The sides of its outline, or `None` for a round hole.
    pub sides: Option<u32>,
}

/// The answer to a [`HoleAsk`].
#[derive(Debug, Clone, PartialEq)]
pub struct HoleGhost {
    /// The model that was asked about.
    pub model: ObjectId,
    /// What was asked.
    pub ask: HoleAsk,
    /// The body the hole takes away, in imported coordinates; none where there is no cavity
    /// behind the place.
    pub drill: Option<Arc<Mesh>>,
    /// Whether holes can be drilled: the model is closed, or a repaired copy of it is.
    pub closed: bool,
    /// What takes the drill to the plate.
    pub to_plate: DAffine3,
}

/// What one set of bodies is drilled into, which is worked out once and kept while the pointer
/// moves.
#[derive(Clone)]
struct Prepared {
    meshes: Vec<Arc<Mesh>>,
    /// None for a model that cannot be drilled.
    walls: Option<Arc<HoleWalls>>,
    closed: bool,
}

/// The hole ghost of the open project.
#[derive(Default)]
pub(crate) struct HoleGhosts {
    model: Option<ObjectId>,
    shown: Option<Arc<HoleGhost>>,
    latest: Latest<HoleAsk, Option<(HoleGhost, Prepared)>>,
    prepared: Option<Prepared>,
    surfaces: Arc<SurfaceCache>,
}

impl HoleGhosts {
    /// Forgets the ghost and what was asked, and stops the work under way.
    pub(crate) fn clear(&mut self) {
        *self = HoleGhosts {
            surfaces: Arc::clone(&self.surfaces),
            ..HoleGhosts::default()
        };
    }
}

/// The model a hole is drilled into, for work on a worker.
struct Walls {
    parts: Vec<(BodyRole, MeshSource, DAffine3)>,
    size: DVec3,
    to_plate: DAffine3,
    meshes: Arc<MeshStore>,
    surfaces: Arc<SurfaceCache>,
    prepared: Option<Prepared>,
}

impl Engine {
    /// Asks for the ghost of a drain hole in `model`; `None` takes the ghost away. While one is
    /// worked out, only the newest ask waits, and the last ghost stays.
    pub fn ask_hole(&mut self, model: ObjectId, ask: Option<HoleAsk>) {
        if ask.is_none() || self.holes.model != Some(model) {
            self.holes.clear();
        }
        self.holes.model = Some(model);
        self.holes.latest.ask(ask);
        self.start_hole();
    }

    /// The last hole ghost worked out.
    pub fn hole_ghost(&self) -> Option<Arc<HoleGhost>> {
        self.holes.shown.clone()
    }

    /// Takes in a hole ghost that is ready and starts the next. True when the ghost has changed.
    pub(crate) fn poll_hole(&mut self) -> bool {
        let Some(end) = self.holes.latest.ended() else {
            return false;
        };
        let changed = match end {
            TaskEnd::Done(Some((ghost, prepared))) => {
                self.holes.shown = Some(Arc::new(ghost));
                self.holes.prepared = Some(prepared);
                true
            }
            TaskEnd::Done(None) | TaskEnd::Cancelled | TaskEnd::Panicked(_) => false,
        };
        self.start_hole();
        changed
    }

    /// Where the model's imported coordinates would go if its place `here` were attached to the
    /// place `there` of the model `to`, with the turn that attaching chooses.
    pub fn attach_ghost(
        &self,
        model: ObjectId,
        here: &Spot,
        to: ObjectId,
        there: &Spot,
    ) -> DAffine3 {
        let frames = self.evaluator().frames();
        let size = size_of(frames.end(model).matrix3);
        let turn = least_turn(&self.shapes(), model, to, here, there);
        let level = attached_end(frames.level(to), there, here, size, turn, 0.0);
        // An attached model is drawn as high above its parent's frame as the parent is.
        let document = self.session().editor().document();
        let raise_mm = frames.end(to).translation.z - frames.level(to).translation.z
            + scene::lift_mm(document, to);
        DAffine3::from_translation(DVec3::Z * raise_mm) * level
    }

    /// The models that shape another one and are not printed.
    pub fn tools(&self) -> &BTreeSet<ObjectId> {
        &self.tools
    }

    /// Starts on the ask that waits, when no hole ghost is being worked out.
    fn start_hole(&mut self) {
        let (Some(model), Some(ask)) = (self.holes.model, self.holes.latest.due()) else {
            return;
        };
        // Without a result there is nothing to drill into, and the last ghost stays.
        let Some(walls) = self.walls(model) else {
            return;
        };
        let task = self
            .pool
            .submit(Queue::LivePreview, "engine.hole_ghost", move |task| {
                hole_ghost(model, ask, walls, task).ok().flatten()
            });
        self.holes.latest.run(task);
    }

    /// What a new drain hole of `model` is drilled into: what comes into the Drain holes step that
    /// takes it, or, where a new step is to be added, what the last step before the supports
    /// gives.
    fn walls(&self, model: ObjectId) -> Option<Walls> {
        let document = self.session().editor().document();
        let end = scene::shape_end(document, model)?;
        let steps = scene::steps_of(document, model);
        let last = steps.iter().position(|&step| step == end)?;
        let drilling = step_after_hollow(document, model, HOLES)
            .and_then(|step| steps.iter().position(|&id| id == step));
        // The step a new hole goes into, or would be added before.
        let next = drilling.unwrap_or(last + 1);
        let from = *steps.get(next.checked_sub(1)?)?;
        let parts = self.evaluator().parts(model, Some(from)).ok()?;
        let frames = self.evaluator().frames();
        // The size the model ends with, which a step's widths and depths are measured at.
        let size = size_of(frames.end(model).matrix3);
        let drawn = self.evaluator().drawn(model).and_then(|drawn| {
            let bodies = &drawn.bodies.bodies;
            let part = bodies.iter().find(|body| body.role == BodyRole::Part)?;
            Some(part.placement)
        });
        let to_plate = drawn.or_else(|| Some(parts.first()?.placement))?;
        Some(Walls {
            parts: parts
                .into_iter()
                .filter(|part| matches!(part.role, BodyRole::Part | BodyRole::Cavity))
                .map(|part| (part.role, part.mesh, part.placement))
                .collect(),
            size,
            to_plate,
            meshes: Arc::clone(&self.meshes),
            surfaces: Arc::clone(&self.holes.surfaces),
            prepared: self.holes.prepared.clone(),
        })
    }
}

/// The ghost that `ask` gets on `walls`, with what it was worked out on; none when a mesh cannot
/// be read.
fn hole_ghost(
    model: ObjectId,
    ask: HoleAsk,
    walls: Walls,
    task: &TaskContext,
) -> Result<Option<(HoleGhost, Prepared)>, Cancelled> {
    let Some(bodies) = walls
        .parts
        .iter()
        .map(|(role, source, placement)| {
            Some(Body {
                mesh: mesh_of(source, &walls.meshes).ok()?,
                placement: *placement,
                role: *role,
                skin: None,
            })
        })
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let meshes: Vec<Arc<Mesh>> = bodies.iter().map(|body| Arc::clone(&body.mesh)).collect();
    let prepared = match walls.prepared {
        Some(prepared)
            if prepared.meshes.len() == meshes.len()
                && prepared
                    .meshes
                    .iter()
                    .zip(&meshes)
                    .all(|(a, b)| Arc::ptr_eq(a, b)) =>
        {
            prepared
        }
        _ => {
            let frame = bodies
                .first()
                .map_or(DAffine3::IDENTITY, |body| body.placement);
            let input = Bodies {
                bodies,
                spare: Vec::new(),
                supports: None,
                frame,
            };
            let (walls, closed) = match HoleWalls::of(&input, &walls.surfaces, task) {
                Ok(walls) => (Some(Arc::new(walls)), true),
                Err(ShapeError::Cancelled) => return Err(Cancelled),
                Err(ShapeError::NotClosed) => (None, false),
                Err(_) => (None, true),
            };
            Prepared {
                meshes,
                walls,
                closed,
            }
        }
    };
    let hole = Hole {
        spot: ask.spot,
        width_mm: ask.width_mm,
        sides: ask.sides,
        plug: false,
    };
    let drill = prepared
        .walls
        .as_ref()
        .and_then(|drilled| drilled.drill(hole, walls.size).1);
    let ghost = HoleGhost {
        model,
        ask,
        drill: drill.map(|(_, drill)| Arc::new(drill.mesh)),
        closed: prepared.closed,
        to_plate: walls.to_plate,
    };
    Ok(Some((ghost, prepared)))
}
