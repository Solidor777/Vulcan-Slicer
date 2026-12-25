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

use crate::{FaceFrom, Piece, ShapeError};

mod shells;
#[cfg(test)]
pub(crate) mod tests;

pub use shells::{crosses, sort_shells};

vulcan_prof::group!(SHAPE, "shape");

/// How often a running boolean asks whether its task is cancelled.
const CANCEL_CHECK: Duration = Duration::from_millis(10);

/// An input body, under the id the library labels its triangles with.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Source {
    id: u32,
    tag: u32,
    body: u32,
}

/// A closed solid whose faces know where they came from.
pub struct Solid {
    pub(crate) manifold: Manifold,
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
        let faces: Vec<u32> = (0..mesh.faces.len() as u32).collect();
        let run_starts = [0, 3 * mesh.faces.len() as u32];
        let manifold = closed_manifold(mesh, &run_starts, &[id], &faces)?;
        let source = Source { id, tag, body: 0 };
        Solid::new(manifold, vec![source], task)
    }

    /// The solid of the bodies of one model: its parts, cavities and infill, each mesh closed and
    /// with its corners joined. Their shells are sorted by how they lie, not by body: a shell that
    /// faces inwards is a cavity of the smallest outward shell around it, a body that is inside
    /// out as a whole is turned, and what overlaps counts once. [`FaceFrom::body`] is the index in
    /// `bodies`.
    pub fn of(tag: u32, bodies: &[&Mesh], task: &TaskContext) -> Result<Solid, ShapeError> {
        vulcan_prof::scope!(SHAPE, "shape.solid");
        task.check()?;
        let mut all = Mesh::default();
        // For each body, the first of its faces in `all`.
        let mut starts = Vec::with_capacity(bodies.len());
        for body in bodies {
            let base = all.vertices.len() as u32;
            starts.push(all.faces.len() as u32);
            all.vertices.extend_from_slice(&body.vertices);
            let moved = body
                .faces
                .iter()
                .map(|face| face.map(|corner| base + corner));
            all.faces.extend(moved);
        }
        let first_id = reserve_ids(bodies.len() as u32);
        let sources: Vec<Source> = (0..bodies.len() as u32)
            .map(|body| Source {
                id: first_id + body,
                tag,
                body,
            })
            .collect();
        let body_of = |face: u32| starts.partition_point(|&start| start <= face) - 1;

        let groups = shells::groups(&mut all, task)?;
        let mut number = vec![u32::MAX; all.vertices.len()];
        let mut parts = Vec::with_capacity(groups.len());
        for group in groups {
            task.check()?;
            // The faces rise, so those of one body lie together and make one run.
            let (mut run_starts, mut run_ids) = (vec![0], Vec::new());
            for run in group.chunk_by(|&a, &b| body_of(a) == body_of(b)) {
                run_ids.push(sources[body_of(run[0])].id);
                run_starts.push(run_starts[run_ids.len() - 1] + 3 * run.len() as u32);
            }
            let faces: Vec<u32> = group
                .iter()
                .map(|&face| face - starts[body_of(face)])
                .collect();
            let mesh = shells::cut_out(&all, &group, &mut number);
            parts.push(closed_manifold(&mesh, &run_starts, &run_ids, &faces)?);
        }
        let manifold = match parts.pop() {
            Some(only) if parts.is_empty() => only,
            last => {
                parts.extend(last);
                evaluate(Manifold::batch_boolean(&parts, OpType::Add), task)?
            }
        };
        Solid::new(manifold, sources, task)
    }

    /// The solid's part and its cavities, as [`sort_shells`] splits them.
    pub fn pieces(&self, task: &TaskContext) -> Result<Vec<Piece>, ShapeError> {
        let (mesh, from) = self.mesh();
        Ok(sort_shells(mesh, from, task)?)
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
        let result = evaluate(self.manifold.boolean(&other.manifold, operation), task)?;
        let sources = [self.sources.as_slice(), &other.sources].concat();
        Solid::new(result, sources, task)
    }

    /// Reads the surface out of `manifold`, with corners rounded to `f32` and equal ones joined.
    pub(crate) fn new(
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

/// The library's solid of a closed mesh, whose triangles come in runs: each starts at the corner
/// index `run_starts` gives, the last entry being the end, and carries the id in `run_ids`.
/// `faces` is the number each triangle is known by within its run's body.
fn closed_manifold(
    mesh: &Mesh,
    run_starts: &[u32],
    run_ids: &[u32],
    faces: &[u32],
) -> Result<Manifold, ShapeError> {
    let corners: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.to_array()).collect();
    let options = MeshGLOptions::new()
        .runs(run_starts, run_ids)
        .face_id(faces);
    let input = MeshGL::new_with_options(&corners, 3, mesh.faces.as_flattened(), options)
        .map_err(refusal)?
        .merge(0.0);
    Manifold::from_meshgl(&input).map_err(refusal)
}

/// Works out a boolean, which the library does when its status is asked for, and stops through
/// the context of the result.
fn evaluate(result: Manifold, task: &TaskContext) -> Result<Manifold, ShapeError> {
    let context = ExecutionContext::new();
    let result = result.with_context(&context);
    let status = cancelling(task, &context, || result.status());
    task.check()?;
    status.map_err(refusal)?;
    Ok(result)
}

/// Runs `call`, and cancels `context` as soon as `task` is cancelled while it runs.
pub(crate) fn cancelling<T>(
    task: &TaskContext,
    context: &ExecutionContext,
    call: impl FnOnce() -> T,
) -> T {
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

pub(crate) fn refusal(error: CsgError) -> ShapeError {
    match error {
        // The type of the status code is not exported, so it is told apart by its name.
        CsgError::ManifoldStatus(code) if format!("{code:?}") == "NotManifold" => {
            ShapeError::NotClosed
        }
        other => ShapeError::Refused(other.to_string()),
    }
}
