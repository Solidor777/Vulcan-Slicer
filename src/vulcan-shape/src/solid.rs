// SPDX-License-Identifier: AGPL-3.0-only
//! Closed solids and their booleans.
//!
//! The booleans are those of the Manifold library (Apache-2.0, <https://github.com/elalish/manifold>).
//! It keeps a closed solid closed, gives the same result on every run, and names for each triangle
//! of a result the input triangle it came from.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use glam::Vec3;
use manifold_csg::{
    CsgError, ExecutionContext, Manifold, MeshGL, MeshGLOptions, OpType, reserve_ids,
};
use vulcan_geom::Mesh;
use vulcan_geom::weld::join_equal_corners;
use vulcan_task::TaskContext;

use crate::{FaceFrom, ShapeError};

#[cfg(test)]
mod tests;

vulcan_prof::group!(SHAPE, "shape");

/// How often a running boolean asks whether its task is cancelled.
const CANCEL_CHECK: Duration = Duration::from_millis(10);

/// An input body, under the id the library labels its triangles with.
#[derive(Debug, Clone, Copy)]
struct Source {
    id: u32,
    tag: u32,
    body: u32,
}

/// A closed solid whose faces know where they came from.
pub struct Solid {
    manifold: Manifold,
    /// The input bodies the solid is made of.
    sources: Vec<Source>,
    /// The surface as `mesh` returns it, made with the solid because that takes a task.
    mesh: Mesh,
    from: Vec<Option<FaceFrom>>,
}

impl Solid {
    /// The solid inside one closed mesh. Its shells must all face the right way and none may
    /// overlap another. `tag` is the name its faces carry in [`FaceFrom::solid`].
    pub fn of_closed(tag: u32, mesh: &Mesh, task: &TaskContext) -> Result<Solid, ShapeError> {
        vulcan_prof::scope!(SHAPE, "shape.solid");
        task.check()?;
        let id = reserve_ids(1);
        let corners: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.to_array()).collect();
        let indices = mesh.faces.as_flattened();
        let faces: Vec<u32> = (0..mesh.faces.len() as u32).collect();
        let (run_starts, run_ids) = ([0, indices.len() as u32], [id]);
        let options = MeshGLOptions::new()
            .runs(&run_starts, &run_ids)
            .face_id(&faces);
        let input = MeshGL::new_with_options(&corners, 3, indices, options)
            .map_err(refusal)?
            .merge(0.0);
        let manifold = Manifold::from_meshgl(&input).map_err(refusal)?;
        let source = Source { id, tag, body: 0 };
        Solid::new(manifold, vec![source], task)
    }

    /// What lies in either solid.
    pub fn join(&self, other: &Solid, task: &TaskContext) -> Result<Solid, ShapeError> {
        self.boolean(other, OpType::Add, task)
    }

    /// What lies in this solid and not in `other`.
    pub fn subtract(&self, other: &Solid, task: &TaskContext) -> Result<Solid, ShapeError> {
        self.boolean(other, OpType::Subtract, task)
    }

    /// What lies in both solids.
    pub fn intersect(&self, other: &Solid, task: &TaskContext) -> Result<Solid, ShapeError> {
        self.boolean(other, OpType::Intersect, task)
    }

    /// Whether nothing is left of the solid.
    pub fn is_empty(&self) -> bool {
        self.manifold.is_empty()
    }

    /// The volume of the solid, in cubic millimetres.
    pub fn volume_mm3(&self) -> f64 {
        self.manifold.volume()
    }

    /// The surface in millimetres, and for each of its faces where it came from.
    pub fn mesh(&self) -> (Mesh, Vec<Option<FaceFrom>>) {
        (self.mesh.clone(), self.from.clone())
    }

    fn boolean(
        &self,
        other: &Solid,
        operation: OpType,
        task: &TaskContext,
    ) -> Result<Solid, ShapeError> {
        vulcan_prof::scope!(SHAPE, "shape.boolean");
        task.check()?;
        let context = ExecutionContext::new();
        // The library works the result out when its status is asked for, and stops through the
        // context of the result.
        let result = self
            .manifold
            .boolean(&other.manifold, operation)
            .with_context(&context);
        let status = cancelling(task, &context, || result.status());
        task.check()?;
        status.map_err(refusal)?;
        let sources = [self.sources.as_slice(), &other.sources].concat();
        Solid::new(result, sources, task)
    }

    /// Reads the surface out of `manifold`, with corners rounded to `f32` and equal ones joined.
    fn new(
        manifold: Manifold,
        sources: Vec<Source>,
        task: &TaskContext,
    ) -> Result<Solid, ShapeError> {
        let out = manifold.to_meshgl64();
        task.check()?;
        let vertices: Vec<Vec3> = out
            .vert_properties()
            .chunks_exact(out.num_prop())
            .map(|p| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))
            .collect();
        let indices = out.tri_verts();
        let (triangles, _) = indices.as_chunks::<3>();
        let faces: Vec<[u32; 3]> = triangles
            .iter()
            .map(|face| face.map(|corner| corner as u32))
            .collect();

        // The triangles come in runs, one for each input body that has a part in the result.
        let (run_starts, face_ids) = (out.run_index(), out.face_id());
        let mut from = vec![None; faces.len()];
        for (run, id) in out.run_original_id().into_iter().enumerate() {
            let source = sources.iter().find(|source| source.id == id);
            let end = run_starts
                .get(run + 1)
                .map_or(indices.len(), |&end| end as usize);
            for face in run_starts[run] as usize / 3..end / 3 {
                from[face] = source.map(|source| FaceFrom {
                    solid: source.tag,
                    body: source.body,
                    face: face_ids[face] as u32,
                });
            }
        }
        task.check()?;

        // Joining leaves out the triangles whose corners fall together, so their entries go too.
        let from = faces
            .iter()
            .zip(from)
            .filter(|(face, _)| {
                let [a, b, c] = face.map(|corner| vertices[corner as usize]);
                a != b && b != c && a != c
            })
            .map(|(_, from)| from)
            .collect();
        let mesh = join_equal_corners(&Mesh::new(vertices, faces), task)?.mesh;
        Ok(Solid {
            manifold,
            sources,
            mesh,
            from,
        })
    }
}

/// Runs `call`, and cancels `context` as soon as `task` is cancelled while it runs.
fn cancelling<T>(task: &TaskContext, context: &ExecutionContext, call: impl FnOnce() -> T) -> T {
    std::thread::scope(|scope| {
        let (done, finished) = mpsc::channel::<()>();
        scope.spawn(move || {
            while finished.recv_timeout(CANCEL_CHECK) == Err(RecvTimeoutError::Timeout) {
                if task.check().is_err() {
                    context.cancel();
                    break;
                }
            }
        });
        let result = call();
        drop(done);
        result
    })
}

fn refusal(error: CsgError) -> ShapeError {
    match error {
        // The type of the status code is not exported, so it is told apart by its name.
        CsgError::ManifoldStatus(code) if format!("{code:?}") == "NotManifold" => {
            ShapeError::NotClosed
        }
        other => ShapeError::Refused(other.to_string()),
    }
}
