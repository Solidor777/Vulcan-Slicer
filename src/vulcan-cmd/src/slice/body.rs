// SPDX-License-Identifier: AGPL-3.0-only
//! The body a slice cures, as a mesh for the 3D view: built on a worker when asked for, from the
//! same pixels as the print file, and dropped when it is no longer asked for or the slice is gone.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use vulcan_graph::ObjectId;
use vulcan_resin::body::{Body, CellGrid, body};
use vulcan_resin::repair::{LayerRepair, apply};
use vulcan_task::{Pool, Queue, Task, TaskContext, TaskEnd};

use super::input::Prepared;
use super::{Made, PlateSlice, lock, run};
use crate::engine::Engine;

/// The body asked for of one slice.
pub(super) struct Held {
    /// The slice it is of.
    of: Weak<Made>,
    /// None once the worker is done.
    task: Option<Task<Option<Body>>>,
    body: Option<Arc<Body>>,
}

/// Draws every layer of `prepared` again, changed as `repairs` says, and meshes what is cured;
/// none when stopped or a mesh cannot be read.
fn build(
    prepared: &Prepared,
    repairs: &BTreeMap<u32, LayerRepair>,
    task: &TaskContext,
) -> Option<Body> {
    vulcan_prof::scope!(crate::CMD, "slice.body");
    let plan = match prepared.plan(task) {
        Ok(plan) => plan,
        Err(error) => {
            tracing::warn!(?error, "the sliced layers cannot be built");
            return None;
        }
    };
    let screen = &prepared.screen;
    let grid = CellGrid::new(screen.pixels, screen.mirrored);
    let layers: Vec<u32> = (0..prepared.layers).collect();
    let none = LayerRepair::default();
    let cells = task
        .map_chunks(&layers, 1, |_, chunk| {
            let cells = chunk.iter().map(|&layer| {
                let repair = repairs.get(&layer).unwrap_or(&none);
                let (runs, _, _) = run::drawn(prepared, &plan, layer);
                grid.layer(&apply(&runs, repair), &repair.added, &repair.removed)
            });
            cells.collect::<Vec<_>>()
        })
        .ok()?;
    let cells = cells.into_iter().flatten().collect();
    let cell_mm = grid.cell_mm(run::pixel_mm(prepared));
    Some(body(cells, cell_mm, prepared.layer_mm))
}

impl PlateSlice {
    /// Starts to build the body of the slice that fits the plate, unless it is held already.
    fn want_body(&mut self, pool: &Pool) {
        let Some(made) = self.current() else {
            return;
        };
        let of = Arc::downgrade(made);
        if self.body.as_ref().is_some_and(|held| held.of.ptr_eq(&of)) {
            return;
        }
        let prepared = Arc::clone(&made.prepared);
        let repairs = made.repairs.clone();
        let task = pool.submit(Queue::Background, "slice.body", move |task| {
            build(&prepared, &repairs, task)
        });
        self.body = Some(Held {
            of,
            task: Some(task),
            body: None,
        });
    }

    /// Takes in a body that has been built, and drops that of a slice that is gone. True when
    /// something changed.
    pub(super) fn poll_body(&mut self, pool: &Pool) -> bool {
        let made = self.made.as_ref().map(Arc::downgrade);
        let Some(held) = &mut self.body else {
            return false;
        };
        if !made.is_some_and(|made| held.of.ptr_eq(&made)) {
            pool.discard(self.body.take());
            return true;
        }
        let Some(end) = held.task.as_mut().and_then(Task::try_take) else {
            return false;
        };
        held.task = None;
        match end {
            TaskEnd::Done(body) => held.body = body.map(Arc::new),
            TaskEnd::Panicked(text) => {
                tracing::error!(%text, "building the sliced layers panicked")
            }
            TaskEnd::Cancelled => {}
        }
        true
    }
}

impl Engine {
    /// Asks for the body the slice of `plate` cures, which [`Engine::sliced_body`] gives once
    /// `pump` has taken it in, or with `wanted` off frees it. Nothing is built while the slice
    /// does not fit the plate.
    pub fn want_body(&mut self, plate: ObjectId, wanted: bool) {
        let mut slices = lock(&self.slices);
        let Some(held) = slices.plates.get_mut(&plate) else {
            return;
        };
        if wanted {
            held.want_body(&self.pool);
        } else if let Some(body) = held.body.take() {
            self.pool.discard(body);
        }
    }

    /// Whether the body of the last slice of `plate` is held or being built.
    pub fn holds_body(&self, plate: ObjectId) -> bool {
        let slices = lock(&self.slices);
        slices
            .plates
            .get(&plate)
            .is_some_and(|held| held.body.is_some())
    }

    /// The body the slice of `plate` cures, once built; none while the slice does not fit the
    /// plate.
    pub fn sliced_body(&self, plate: ObjectId) -> Option<Arc<Body>> {
        let slices = lock(&self.slices);
        let held = slices.plates.get(&plate)?;
        let made = Arc::downgrade(held.current()?);
        let body = held.body.as_ref().filter(|body| body.of.ptr_eq(&made))?;
        body.body.clone()
    }
}
