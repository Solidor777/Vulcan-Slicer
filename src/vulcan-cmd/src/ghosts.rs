// SPDX-License-Identifier: AGPL-3.0-only
//! What the pointer shows before a click: the drain hole it would drill and the place an attached
//! model would go to. Also the models that shape another one, which are drawn as ghosts.

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_geom::anchor::{Surface, find};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::eval::MeshSource;
use vulcan_graph::frames::attached_end;
use vulcan_graph::scene::{self, HOLES};
use vulcan_graph::{BodyRole, ObjectId};
use vulcan_io::MeshStore;
use vulcan_shape::holes::{Hole, drill};
use vulcan_shape::solid::Solid;
use vulcan_shape::{PieceKind, ShapeError};
use vulcan_task::{Cancelled, Queue, Task, TaskContext, TaskEnd};

use crate::engine::Engine;
use crate::objects::least_turn;
use crate::slice::mesh_of;

#[cfg(test)]
pub(crate) mod tests;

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
    /// What takes the drill to the plate.
    pub to_plate: DAffine3,
}

/// The cavity of one set of walls, which is worked out once and kept while the pointer moves.
#[derive(Clone)]
struct Cavity {
    walls: Vec<Arc<Mesh>>,
    mesh: Option<Arc<Mesh>>,
}

/// The hole ghost of the open project.
#[derive(Default)]
pub(crate) struct HoleGhosts {
    model: Option<ObjectId>,
    shown: Option<Arc<HoleGhost>>,
    latest: Latest<HoleAsk, Option<(HoleGhost, Cavity)>>,
    cavity: Option<Cavity>,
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
    parts: Vec<(BodyRole, MeshSource)>,
    size: DVec3,
    to_plate: DAffine3,
    meshes: Arc<MeshStore>,
    surfaces: Arc<SurfaceCache>,
    cavity: Option<Cavity>,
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
            TaskEnd::Done(Some((ghost, cavity))) => {
                self.holes.shown = Some(Arc::new(ghost));
                self.holes.cavity = Some(cavity);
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
        let own = frames.end(model).matrix3;
        let size = DVec3::new(
            own.x_axis.length(),
            own.y_axis.length(),
            own.z_axis.length(),
        );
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

    /// What a new drain hole of `model` is drilled into: what comes into its last Drain holes step
    /// before the supports, or what the last step before the supports gives.
    fn walls(&self, model: ObjectId) -> Option<Walls> {
        let document = self.session().editor().document();
        let end = scene::shape_end(document, model)?;
        let steps = scene::steps_of(document, model);
        let last = steps.iter().position(|&step| step == end)?;
        let drilling = steps[..=last].iter().rposition(|&step| {
            document
                .object(step)
                .is_some_and(|step| step.kind().to_string() == HOLES)
        });
        // The step a new hole goes into, or would be added before.
        let next = drilling.unwrap_or(last + 1);
        let from = *steps.get(next.checked_sub(1)?)?;
        let parts = self.evaluator().parts(model, Some(from)).ok()?;
        let frames = self.evaluator().frames();
        let frame = steps
            .get(next)
            .map_or_else(|| frames.end(model), |&step| frames.before(model, step));
        let size = DVec3::new(
            frame.matrix3.x_axis.length(),
            frame.matrix3.y_axis.length(),
            frame.matrix3.z_axis.length(),
        );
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
                .map(|part| (part.role, part.mesh))
                .collect(),
            size,
            to_plate,
            meshes: Arc::clone(&self.meshes),
            surfaces: Arc::clone(&self.holes.surfaces),
            cavity: self.holes.cavity.clone(),
        })
    }
}

/// The ghost that `ask` gets on `walls`, with the cavity it was worked out with; none when a mesh
/// cannot be read.
fn hole_ghost(
    model: ObjectId,
    ask: HoleAsk,
    walls: Walls,
    task: &TaskContext,
) -> Result<Option<(HoleGhost, Cavity)>, Cancelled> {
    let Some(bodies) = walls
        .parts
        .iter()
        .map(|(role, source)| Some((*role, mesh_of(source, &walls.meshes).ok()?)))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let meshes: Vec<Arc<Mesh>> = bodies.iter().map(|(_, mesh)| Arc::clone(mesh)).collect();
    let cavity = match walls.cavity {
        Some(cavity)
            if cavity.walls.len() == meshes.len()
                && cavity
                    .walls
                    .iter()
                    .zip(&meshes)
                    .all(|(a, b)| Arc::ptr_eq(a, b)) =>
        {
            cavity
        }
        _ => Cavity {
            mesh: cavity_of(&meshes, task)?,
            walls: meshes,
        },
    };
    let parts: Vec<&Arc<Mesh>> = bodies
        .iter()
        .filter(|(role, _)| *role == BodyRole::Part)
        .map(|(_, mesh)| mesh)
        .collect();
    let trees = parts
        .iter()
        .map(|mesh| walls.surfaces.of(mesh, task))
        .collect::<Result<Vec<_>, _>>()?;
    let surfaces: Vec<Surface<'_>> = parts
        .iter()
        .zip(&trees)
        .map(|(mesh, tree)| Surface { mesh, tree })
        .collect();
    let hollow_tree = cavity
        .mesh
        .as_ref()
        .map(|mesh| walls.surfaces.of(mesh, task))
        .transpose()?;
    let hollow = cavity
        .mesh
        .as_ref()
        .zip(hollow_tree.as_ref())
        .map(|(mesh, tree)| Surface { mesh, tree });
    let drill = find(&surfaces, &ask.spot, walls.size).and_then(|found| {
        let hole = Hole {
            spot: found.spot,
            width_mm: ask.width_mm,
            sides: ask.sides,
            plug: false,
        };
        drill(&hole, &surfaces[found.body], hollow.as_ref(), walls.size)
    });
    let ghost = HoleGhost {
        model,
        ask,
        drill: drill.map(|drill| Arc::new(drill.mesh)),
        to_plate: walls.to_plate,
    };
    Ok(Some((ghost, cavity)))
}

/// All cavities of the model with the walls `walls` as one mesh, as the Drain holes step takes
/// them; none without a cavity and for walls that are not closed.
fn cavity_of(walls: &[Arc<Mesh>], task: &TaskContext) -> Result<Option<Arc<Mesh>>, Cancelled> {
    let walls: Vec<&Mesh> = walls.iter().map(|mesh| &**mesh).collect();
    let pieces = match Solid::of(0, &walls, task).and_then(|solid| solid.pieces(task)) {
        Ok(pieces) => pieces,
        Err(ShapeError::Cancelled) => return Err(Cancelled),
        Err(_) => return Ok(None),
    };
    let cavity = pieces
        .into_iter()
        .find(|piece| piece.kind == PieceKind::Cavity);
    Ok(cavity.map(|piece| Arc::new(piece.mesh)))
}
