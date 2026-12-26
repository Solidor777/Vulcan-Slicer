// SPDX-License-Identifier: AGPL-3.0-only
//! What is worked out once for each mesh: its hull, how many of its edges are open, how many of
//! its shells face the wrong way, how many are cavities and whether a face lies on the wall of a
//! hollow. All read the whole mesh, so a worker does it. The result is known by the mesh's hash, so
//! that a mesh that was dropped from memory and read again needs no new facts.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use vulcan_geom::hull::{Hull, convex_hull};
use vulcan_geom::repair::flaws;
use vulcan_geom::{INSIDE, Mesh, MeshHash};
use vulcan_graph::eval::MeshSource;
use vulcan_io::MeshStore;
use vulcan_task::{Pool, Queue, Task, TaskContext, TaskEnd};

/// What is known about one mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshFacts {
    /// The convex hull, in the mesh's coordinates.
    pub hull: Hull,
    /// The edges walked more often one way than the other. A mesh without any encloses a volume.
    pub open_edges: usize,
    /// The shells that face the wrong way, counted while no edge is open.
    pub inward_shells: usize,
    /// The closed shells that face inwards inside another, counted while no edge is open.
    pub cavities: usize,
    /// Whether a face lies on the wall of a hollow that a step made.
    pub inside: bool,
}

/// Where the facts of one mesh stand.
pub(crate) enum Lookup {
    /// A worker is on them.
    Working,
    /// The hash of the mesh and its facts.
    Known(MeshHash, Arc<MeshFacts>),
    /// The mesh could not be read.
    Failed,
}

impl Lookup {
    pub(crate) fn facts(self) -> Option<Arc<MeshFacts>> {
        match self {
            Lookup::Known(_, facts) => Some(facts),
            Lookup::Working | Lookup::Failed => None,
        }
    }
}

/// What tells apart the meshes asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Asked {
    /// A mesh in memory, by its address.
    Held(usize),
    /// A mesh in the mesh store only.
    Stored(MeshHash),
}

enum State {
    /// Gives the hash of the mesh once its facts are known; none when it cannot be read.
    Working(Task<Option<MeshHash>>),
    Hashed(MeshHash),
    Failed,
}

struct Entry {
    /// For a mesh in memory, keeps its address from being given to another one.
    mesh: Weak<Mesh>,
    state: State,
}

/// The facts worked out so far, shared with the workers.
type Known = Arc<Mutex<HashMap<MeshHash, Arc<MeshFacts>>>>;

/// The facts of the meshes seen so far.
pub(crate) struct FactStore {
    meshes: Arc<MeshStore>,
    known: Known,
    asked: Mutex<HashMap<Asked, Entry>>,
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FactStore {
    /// No facts yet, with the meshes that are not in memory read from `meshes`.
    pub(crate) fn new(meshes: Arc<MeshStore>) -> FactStore {
        FactStore {
            meshes,
            known: Known::default(),
            asked: Mutex::default(),
        }
    }

    /// The facts of the mesh `source`. The first call for a mesh starts to work them out.
    pub(crate) fn of(&self, pool: &Pool, source: &MeshSource) -> Lookup {
        let asked = match source {
            MeshSource::Held(mesh) => Asked::Held(Arc::as_ptr(mesh) as usize),
            &MeshSource::Stored(hash) => {
                if let Some(facts) = lock(&self.known).get(&hash) {
                    return Lookup::Known(hash, Arc::clone(facts));
                }
                Asked::Stored(hash)
            }
        };
        let mut entries = lock(&self.asked);
        let entry = entries.entry(asked).or_insert_with(|| {
            let mesh = match source {
                MeshSource::Held(mesh) => Arc::downgrade(mesh),
                MeshSource::Stored(_) => Weak::new(),
            };
            let (source, meshes, known) = (
                source.clone(),
                Arc::clone(&self.meshes),
                Arc::clone(&self.known),
            );
            let task = pool.submit(Queue::Background, "mesh.facts", move |task| {
                work_out(source, &meshes, &known, task)
            });
            Entry {
                mesh,
                state: State::Working(task),
            }
        });
        match entry.state {
            State::Hashed(hash) => match lock(&self.known).get(&hash) {
                Some(facts) => Lookup::Known(hash, Arc::clone(facts)),
                None => Lookup::Failed,
            },
            State::Working(_) => Lookup::Working,
            State::Failed => Lookup::Failed,
        }
    }

    /// Takes in the facts that have been worked out and forgets the meshes that are gone. True
    /// when facts came in.
    pub(crate) fn take_ended(&self) -> bool {
        let mut came = false;
        lock(&self.asked).retain(|asked, entry| {
            if let State::Working(task) = &mut entry.state {
                let Some(end) = task.try_take() else {
                    return true;
                };
                came = true;
                entry.state = match end {
                    TaskEnd::Done(Some(hash)) => State::Hashed(hash),
                    TaskEnd::Done(None) | TaskEnd::Cancelled => State::Failed,
                    TaskEnd::Panicked(text) => {
                        tracing::error!(%text, "reading a mesh panicked");
                        State::Failed
                    }
                };
            }
            match asked {
                Asked::Held(_) => entry.mesh.strong_count() > 0,
                // Its facts are found by the hash.
                Asked::Stored(_) => !matches!(entry.state, State::Hashed(_)),
            }
        });
        came
    }

    /// Forgets which meshes could not be read, for when their files may have arrived.
    pub(crate) fn retry(&self) {
        lock(&self.asked).retain(|_, entry| !matches!(entry.state, State::Failed));
    }

    /// Forgets every mesh, for another project.
    pub(crate) fn clear(&mut self) {
        // A new table: a worker on an old mesh still puts its facts into the old one.
        self.known = Known::default();
        self.asked = Mutex::default();
    }

    /// Whether no facts are on their way.
    pub(crate) fn is_settled(&self) -> bool {
        !lock(&self.asked)
            .values()
            .any(|entry| matches!(entry.state, State::Working(_)))
    }
}

/// Puts the facts of the mesh `source` into `known` and gives its hash, on a worker.
fn work_out(
    source: MeshSource,
    meshes: &MeshStore,
    known: &Known,
    task: &TaskContext,
) -> Option<MeshHash> {
    let (mesh, hash) = match source {
        MeshSource::Held(mesh) => {
            let hash = mesh.hash();
            (mesh, hash)
        }
        MeshSource::Stored(hash) => match meshes.get(hash) {
            Ok(mesh) => (mesh, hash),
            Err(error) => {
                tracing::warn!(%error, "a mesh could not be read");
                return None;
            }
        },
    };
    if lock(known).contains_key(&hash) {
        return Some(hash);
    }
    let flaws = flaws(&mesh, task).ok()?;
    task.check().ok()?;
    // The hull library asserts on some meshes. Every corner then stands for the hull, as
    // `convex_hull` does for its errors: the box is right and no area is offered.
    let hull = catch_unwind(AssertUnwindSafe(|| convex_hull(&mesh))).unwrap_or_else(|_| {
        tracing::error!("working out a hull panicked");
        Hull {
            points: mesh.vertices.clone(),
            faces: Vec::new(),
        }
    });
    let facts = MeshFacts {
        hull,
        open_edges: flaws.open_edges,
        inward_shells: flaws.inward_shells,
        cavities: flaws.cavities,
        inside: (0..mesh.faces.len()).any(|face| mesh.origin(face) & INSIDE != 0),
    };
    lock(known).insert(hash, Arc::new(facts));
    Some(hash)
}
