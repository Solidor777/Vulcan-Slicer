// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Making a broken mesh closed: the stages of a repair and the check that ends it.

mod duplicates;
mod flat;
mod holes;
mod join;
mod orient;
mod seams;
mod shells;
pub(crate) mod topology;
mod triangulate;
mod triangulation;

use glam::Vec3;
use thiserror::Error;
use vulcan_task::{Cancelled, TaskContext};

use crate::Mesh;
use crate::weld::join_telling;
pub use holes::fill_holes;
pub use orient::{Shells, orient_outward};
use topology::{EdgeUse, edge_groups, edge_uses};

#[cfg(test)]
mod tests;

/// The items of a mesh one piece of a parallel loop takes.
const PIECE: usize = 4096;

/// What a repair does beyond the stages it always runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RepairSettings {
    /// How far apart two corners, or a corner and an open edge, may be and still be joined, in
    /// millimetres.
    pub join_distance_mm: f64,
    /// Whether the holes left after joining are closed with new triangles.
    pub fill_holes: bool,
}

/// A repaired mesh and what the repair did to get it.
#[derive(Debug, Clone, PartialEq)]
pub struct Repaired {
    /// The closed mesh, each face with the number of the face it came from.
    pub mesh: Mesh,
    /// For each face of `mesh`, the index of the face of the mesh repaired that it came from; a face
    /// that fills a hole names a face at the rim of the hole.
    pub from: Vec<u32>,
    /// Holes closed with new triangles.
    pub holes_filled: usize,
    /// Corners merged into a near one, or laid into an open edge they stood on.
    pub corners_joined: usize,
    /// Triangles removed because they were flat or lay on another one.
    pub faces_dropped: usize,
    /// Loose open scraps removed.
    pub shells_dropped: usize,
    /// Closed shells turned inside out as a whole.
    pub shells_turned: usize,
}

/// Why a mesh was not repaired.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum RepairError {
    /// The task was cancelled.
    #[error("The repair was cancelled.")]
    Cancelled,
    /// The mesh cannot be closed.
    #[error("The mesh still has {} open edges.", edges.len())]
    StillOpen {
        /// The two ends of each open edge, in millimetres.
        edges: Vec<[Vec3; 2]>,
    },
}

impl From<Cancelled> for RepairError {
    fn from(_: Cancelled) -> RepairError {
        RepairError::Cancelled
    }
}

/// Repairs `mesh` in this order: flat and double triangles go, near corners are joined, loose
/// open scraps go, shells are turned to face the right way, holes are closed if asked for. A shell
/// inside another keeps facing inward. Fails when an open edge is left, or nothing of the mesh.
pub fn repair(
    mesh: &Mesh,
    settings: &RepairSettings,
    task: &TaskContext,
) -> Result<Repaired, RepairError> {
    let distance = settings.join_distance_mm as f32;
    // Every stage keeps `from` in step with the faces of `work`.
    let mut from = Vec::with_capacity(mesh.faces.len());
    let joined = join_telling(mesh, task, |face| from.push(face as u32))?;
    let mut work = joined.mesh;
    let mut faces_dropped = joined.left_out;
    faces_dropped += flat::collapse_flat_faces(&mut work, &mut from, task)?;
    faces_dropped += duplicates::remove_duplicate_faces(&mut work, &mut from, task)?;

    let near = join::join_near_corners(&mut work, &mut from, distance, task)?;
    faces_dropped += near.faces_dropped;
    let corners_joined =
        near.corners_joined + seams::stitch_seams(&mut work, &mut from, distance, task)?;
    faces_dropped += duplicates::remove_duplicate_faces(&mut work, &mut from, task)?;

    let shells_dropped = shells::drop_small_shells(&mut work, &mut from, task)?;
    let mut shells_turned = orient::orient_outward(&mut work, task)?;
    let mut holes_filled = 0;
    if settings.fill_holes {
        holes_filled = holes::fill_holes(&mut work, &mut from, task)?;
        if holes_filled > 0 {
            // A patch over a fin or a lone face lies on it, and the two go together.
            faces_dropped += duplicates::remove_duplicate_faces(&mut work, &mut from, task)?;
            shells_turned += orient::orient_outward(&mut work, task)?;
        }
    }

    let edges = open_edges(&work, task)?;
    if !edges.is_empty() {
        return Err(RepairError::StillOpen { edges });
    }
    // A mesh that is one sheet cancels against its own patch: nothing is not a repair.
    if work.faces.is_empty() {
        let edges = open_edges(mesh, task)?;
        return Err(RepairError::StillOpen { edges });
    }
    // Leaves out the corners only removed triangles used.
    let mut count = 0;
    let closed = join_telling(&work, task, |face| {
        from[count] = from[face];
        count += 1;
    })?;
    from.truncate(count);
    let origins = if mesh.origins.is_empty() {
        Vec::new()
    } else {
        from.iter()
            .map(|&face| mesh.origin(face as usize))
            .collect()
    };
    Ok(Repaired {
        mesh: closed.mesh.with_origins(origins),
        from,
        holes_filled,
        corners_joined,
        faces_dropped,
        shells_dropped,
        shells_turned,
    })
}

/// What keeps a mesh from enclosing its volume the right way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flaws {
    /// The edges walked more often one way than the other.
    pub open_edges: usize,
    /// The shells a repair would turn inside out as a whole: a shell with nothing around it that
    /// faces inwards, and what it holds. A cavity, which faces inwards inside a body, is none.
    /// Counted only while no edge is open.
    pub inward_shells: usize,
    /// The closed shells that face inwards inside another, as they should. Counted only while no
    /// edge is open.
    pub cavities: usize,
}

/// The [`Flaws`] of `mesh`, whose corners must be joined.
pub fn flaws(mesh: &Mesh, task: &TaskContext) -> Result<Flaws, Cancelled> {
    let uses = edge_uses(mesh, task)?;
    let open_edges = unbalanced(&uses).count();
    let (inward_shells, cavities) = if open_edges == 0 {
        orient::facing(mesh, &uses, task)?
    } else {
        (0, 0)
    };
    Ok(Flaws {
        open_edges,
        inward_shells,
        cavities,
    })
}

/// The groups of `uses` walked more often one way than the other.
fn unbalanced(uses: &[EdgeUse]) -> impl Iterator<Item = &[EdgeUse]> {
    edge_groups(uses)
        .filter(|group| 2 * group.iter().filter(|one| one.forward).count() != group.len())
}

/// The edges of `mesh` walked more often one way than the other, each once, as its two ends. A
/// mesh without any encloses a volume.
pub fn open_edges(mesh: &Mesh, task: &TaskContext) -> Result<Vec<[Vec3; 2]>, Cancelled> {
    let uses = edge_uses(mesh, task)?;
    Ok(unbalanced(&uses)
        .map(|group| {
            let (low, high) = group[0].edge;
            [mesh.vertices[low as usize], mesh.vertices[high as usize]]
        })
        .collect())
}

/// Drops the faces `keep` says no to, and their entries of `from`.
fn retain_faces(
    mesh: &mut Mesh,
    from: &mut Vec<u32>,
    mut keep: impl FnMut(usize, [u32; 3]) -> bool,
) {
    let mut kept = 0;
    for at in 0..mesh.faces.len() {
        if keep(at, mesh.faces[at]) {
            mesh.faces[kept] = mesh.faces[at];
            from[kept] = from[at];
            kept += 1;
        }
    }
    mesh.faces.truncate(kept);
    from.truncate(kept);
}

/// The normal of a triangle, its length twice the area in mm²: zero for a flat one.
fn cross([a, b, c]: [Vec3; 3]) -> Vec3 {
    (b - a).cross(c - a)
}
