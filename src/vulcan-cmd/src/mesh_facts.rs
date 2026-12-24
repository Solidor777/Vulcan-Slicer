// SPDX-License-Identifier: AGPL-3.0-only
//! What is worked out once for each mesh: its hull and how many of its edges are open. Both read
//! the whole mesh, so a worker does it, and the result lives as long as the mesh.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use vulcan_geom::Mesh;
use vulcan_geom::hull::{Hull, convex_hull};
use vulcan_geom::repair::open_edges;
use vulcan_task::{Cancelled, Pool, Queue, Task, TaskEnd};

/// What is known about one mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshFacts {
    /// The convex hull, in the mesh's coordinates.
    pub hull: Hull,
    /// The edges walked more often one way than the other. A mesh without any encloses a volume.
    pub open_edges: usize,
}

enum State {
    Working(Task<Result<MeshFacts, Cancelled>>),
    Known(Arc<MeshFacts>),
    Failed,
}

struct Held {
    /// Keeps the address of the mesh from being given to another one.
    mesh: Weak<Mesh>,
    state: State,
}

/// The facts of the meshes seen so far, by the address of each mesh.
#[derive(Default)]
pub(crate) struct FactStore {
    held: Mutex<HashMap<usize, Held>>,
}

impl FactStore {
    fn lock(&self) -> MutexGuard<'_, HashMap<usize, Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The facts of `mesh`, or none while they are not known. The first call for a mesh starts to
    /// work them out.
    pub(crate) fn of(&self, pool: &Pool, mesh: &Arc<Mesh>) -> Option<Arc<MeshFacts>> {
        let mut held = self.lock();
        let entry = held.entry(Arc::as_ptr(mesh) as usize).or_insert_with(|| {
            let read = Arc::clone(mesh);
            let task = pool.submit(Queue::Background, "mesh.facts", move |task| {
                let open_edges = open_edges(&read, task)?.len();
                task.check()?;
                Ok(MeshFacts {
                    hull: convex_hull(&read),
                    open_edges,
                })
            });
            Held {
                mesh: Arc::downgrade(mesh),
                state: State::Working(task),
            }
        });
        match &entry.state {
            State::Known(facts) => Some(Arc::clone(facts)),
            State::Working(_) | State::Failed => None,
        }
    }

    /// Takes in the facts that have been worked out and forgets the meshes that are gone. True
    /// when facts came in.
    pub(crate) fn take_ended(&self) -> bool {
        let mut came = false;
        self.lock().retain(|_, held| {
            if let State::Working(task) = &mut held.state {
                let Some(end) = task.try_take() else {
                    return true;
                };
                came = true;
                held.state = match end {
                    TaskEnd::Done(Ok(facts)) => State::Known(Arc::new(facts)),
                    TaskEnd::Done(Err(Cancelled)) | TaskEnd::Cancelled => State::Failed,
                    TaskEnd::Panicked(text) => {
                        tracing::error!(%text, "reading a mesh panicked");
                        State::Failed
                    }
                };
            }
            held.mesh.strong_count() > 0
        });
        came
    }

    /// Whether no facts are on their way.
    pub(crate) fn is_settled(&self) -> bool {
        !self
            .lock()
            .values()
            .any(|held| matches!(held.state, State::Working(_)))
    }
}
