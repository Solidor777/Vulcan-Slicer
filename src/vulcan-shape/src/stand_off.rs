// SPDX-License-Identifier: AGPL-3.0-only
//! Bringing a surface drawn from a grid of distances to its true distance from a mesh.
//!
//! A grid rounds an inner corner with flat triangles, whose corners the drawing moves and whose
//! middles cut toward the mesh. So each corner is set against the triangles of the mesh
//! themselves, and where a face still passes too near, at the middle of a side or at its centre,
//! its corners go further out by what it lacks. The distance is checked at those points and not at
//! every point of a face.

use glam::{DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Cancelled, TaskContext};

/// How near its distance a corner is brought, mm.
pub(crate) const SETTLED_MM: f64 = 1e-6;

/// The most steps that bring one corner to its distance. In an inner corner each step goes to one
/// of the walls, and the distance to the other shrinks by the square of the cosine between them.
const STEPS: usize = 12;

/// The times the faces that pass too near are moved off.
const PASSES: usize = 6;

/// The corners and faces one piece of a parallel loop takes.
const PIECE: usize = 2048;

/// Which way a corner is brought to its distance.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Brought {
    /// Only out, from nearer than its distance.
    Out,
    /// Out or in. The mesh is searched this far, mm, which has to pass every distance asked for.
    Onto { search_mm: f64 },
}

/// Moves the corners of `surface` to `level_mm` from `mesh`, whose tree is `tree`, as `brought` says,
/// and then further out until `lack` of the distance of every looked-at point of every face is 0 or
/// less, at most [`PASSES`] times. `lack` gives how much further off a face has to go for a point at
/// that distance, mm.
pub(crate) fn stand_off(
    surface: &mut Mesh,
    mesh: &Mesh,
    tree: &SurfaceTree,
    level_mm: f64,
    brought: Brought,
    lack_of: impl Fn(f64) -> f64 + Sync,
    task: &TaskContext,
) -> Result<(), Cancelled> {
    let settle = |corner: Vec3, target: f64| {
        let mut point = corner.as_dvec3();
        let search = match brought {
            Brought::Out => target,
            Brought::Onto { search_mm } => search_mm,
        };
        for _ in 0..STEPS {
            let Some(hit) = tree.nearest(mesh, point, search, None, None) else {
                break;
            };
            let off = point - hit.at;
            let distance = off.length();
            let settled = match brought {
                Brought::Out => distance >= target - SETTLED_MM,
                Brought::Onto { .. } => (distance - target).abs() <= SETTLED_MM,
            };
            if settled || distance <= SETTLED_MM {
                break;
            }
            point = hit.at + off * (target / distance);
        }
        point.as_vec3()
    };
    // For a point of a face. Nothing further off than this is too near.
    let reach = match brought {
        Brought::Out => level_mm,
        Brought::Onto { search_mm } => search_mm,
    };
    let nearest = |point: DVec3| tree.nearest(mesh, point, reach, None, None);

    let mut targets = vec![level_mm; surface.vertices.len()];
    // For each corner, how much further off it has to go. The first pass moves all of them.
    let mut lack = vec![0.0_f64; surface.vertices.len()];
    for pass in 0..=PASSES {
        task.for_chunks_mut(&mut surface.vertices, PIECE, |piece, corners| {
            let at = piece * PIECE;
            let asked = targets[at..].iter().zip(&lack[at..]);
            for (corner, (&target, &lack)) in corners.iter_mut().zip(asked) {
                if pass == 0 || lack > 0.0 {
                    *corner = settle(*corner, target);
                }
            }
        })?;
        if pass == PASSES {
            break;
        }
        let missing = task.map_chunks(&surface.faces, PIECE, |_, faces| {
            faces
                .iter()
                .map(|face| {
                    // A face none of whose corners has moved was found to pass far enough off.
                    if pass > 0 && face.iter().all(|&corner| lack[corner as usize] <= 0.0) {
                        return 0.0;
                    }
                    let [a, b, c] = face.map(|corner| surface.vertices[corner as usize].as_dvec3());
                    [
                        (a + b) / 2.0,
                        (b + c) / 2.0,
                        (c + a) / 2.0,
                        (a + b + c) / 3.0,
                    ]
                    .into_iter()
                    .filter_map(nearest)
                    .map(|hit| lack_of(hit.distance_mm))
                    .fold(0.0, f64::max)
                })
                .collect::<Vec<_>>()
        })?;
        lack.fill(0.0);
        for (face, &missing) in surface.faces.iter().zip(missing.iter().flatten()) {
            for &corner in face {
                lack[corner as usize] = lack[corner as usize].max(missing);
            }
        }
        if lack.iter().all(|&lack| lack <= 0.0) {
            break;
        }
        for (target, &lack) in targets.iter_mut().zip(&lack) {
            *target += lack;
        }
    }
    Ok(())
}
