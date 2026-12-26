// SPDX-License-Identifier: AGPL-3.0-only
//! The shells of a mesh: how a model's shells group into solids, which of a result's shells are
//! cavities, and whether a shell passes through itself.

use glam::DVec3;
use vulcan_geom::repair::Shells;
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Box3, Mesh};
use vulcan_task::{Cancelled, TaskContext};

use crate::{FaceFrom, Piece, PieceKind};

/// The faces one piece of the search for crossings takes.
const FACES: usize = 256;

/// How near the other's plane a corner counts as on it, and the shortest stretch along which two
/// triangles count as crossing, millimetres. Rounding corners to `f32` moves them by less than
/// this within a build volume.
const CROSSING_MM: f64 = 1e-4;

/// The deepest fold that is not told, millimetres: how far each of two crossing triangles may reach
/// to the far side of the other's plane. A surface drawn from a grid of distances, such as a cutter
/// made larger and what is cut with it, folds over itself in places by up to 0.012 mm (an L, a U
/// and a model of 23,428 faces, 0.2 mm and 1 mm larger). Cutting, joining and splitting through
/// such folds give closed solids that hold the right points, so they are not worth a warning.
///
/// The depth is that of one pair of triangles: two sheets that pass through each other are also
/// left out where their triangles are smaller than this.
const FOLD_MM: f64 = 0.02;

/// Turns every body of `mesh` that is inside out as a whole, and returns the faces of each closed
/// shell that faces outwards together with those of its cavities: an inward shell belongs to the
/// smallest outward shell around it. An open shell stands alone.
pub(super) fn groups(mesh: &mut Mesh, task: &TaskContext) -> Result<Vec<Vec<u32>>, Cancelled> {
    let shells = Shells::of(mesh, task)?;
    let holders = shells.holders(mesh, task)?;
    let count = shells.closed.len();
    // Whether the outermost shell around each shell faces inwards, which turns all it holds.
    let turned: Vec<bool> = (0..count)
        .map(|shell| shells.six_volume[around(&holders, shell).last().unwrap_or(shell)] < 0.0)
        .collect();
    let outward =
        |shell: usize| shells.closed[shell] && (shells.six_volume[shell] > 0.0) != turned[shell];
    let mut faces = vec![Vec::new(); count];
    for (face, &shell) in shells.of_face.iter().enumerate() {
        let shell = shell as usize;
        let group = around(&holders, shell).find(|&one| outward(one));
        faces[group.unwrap_or(shell)].push(face as u32);
        if turned[shell] {
            mesh.faces[face].swap(1, 2);
        }
    }
    faces.retain(|faces| !faces.is_empty());
    Ok(faces)
}

/// `shell` and the shells around it, from the inside out.
fn around(holders: &[Option<u32>], shell: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(shell), |&one| {
        holders[one].map(|holder| holder as usize)
    })
}

/// The mesh of the given faces of `mesh`, with their numbers, on the corners they use. `number`
/// has an entry of `u32::MAX` for each corner of `mesh`, and is left so.
pub(super) fn cut_out(mesh: &Mesh, faces: &[u32], number: &mut [u32]) -> Mesh {
    let mut vertices = Vec::new();
    let mut used = Vec::new();
    let triangles = faces
        .iter()
        .map(|&face| {
            mesh.faces[face as usize].map(|corner| {
                let new = &mut number[corner as usize];
                if *new == u32::MAX {
                    *new = vertices.len() as u32;
                    vertices.push(mesh.vertices[corner as usize]);
                    used.push(corner);
                }
                *new
            })
        })
        .collect();
    for corner in used {
        number[corner as usize] = u32::MAX;
    }
    let origins = faces
        .iter()
        .map(|&face| mesh.origin(face as usize))
        .collect();
    Mesh::new(vertices, triangles).with_origins(origins)
}

/// Splits `mesh`, whose corners must be joined, into its part and its cavities: a closed shell
/// that faces inwards inside the part is cavity, everything else is part. `from` has an entry for
/// each face of `mesh`. Returns the part and then the cavities, each as one piece, leaving out a
/// piece without faces.
pub fn sort_shells(
    mesh: Mesh,
    from: Vec<Option<FaceFrom>>,
    task: &TaskContext,
) -> Result<Vec<Piece>, Cancelled> {
    let shells = Shells::of(&mesh, task)?;
    let holders = shells.holders(&mesh, task)?;
    let cavity: Vec<bool> = (0..shells.closed.len())
        .map(|shell| {
            shells.closed[shell]
                && shells.six_volume[shell] < 0.0
                && around(&holders, shell).any(|one| shells.six_volume[one] > 0.0)
        })
        .collect();
    let mut number = vec![u32::MAX; mesh.vertices.len()];
    let mut pieces = Vec::new();
    for (kind, is_cavity) in [(PieceKind::Part, false), (PieceKind::Cavity, true)] {
        task.check()?;
        let faces: Vec<u32> = (0..mesh.faces.len() as u32)
            .filter(|&face| cavity[shells.of_face[face as usize] as usize] == is_cavity)
            .collect();
        if !faces.is_empty() {
            pieces.push(Piece {
                kind,
                mesh: cut_out(&mesh, &faces, &mut number),
                from: faces.iter().map(|&face| from[face as usize]).collect(),
            });
        }
    }
    Ok(pieces)
}

/// Whether two triangles of one shell of `mesh`, whose corners must be joined, pass through each
/// other inside `near`, deeper than a fold of [`FOLD_MM`].
pub fn crosses(mesh: &Mesh, near: &Box3, task: &TaskContext) -> Result<bool, Cancelled> {
    let shells = Shells::of(mesh, task)?;
    let tree = SurfaceTree::new(mesh, task)?;
    let mut found = Vec::new();
    let reach = near.size().length() * 0.5;
    tree.faces_within(mesh, near.centre(), reach, &mut found);
    let mut boxes: Vec<(u32, Box3)> = found
        .into_iter()
        .filter_map(|face| {
            let corners = mesh.corners(face as usize).map(|corner| corner.as_dvec3());
            Some((face, Box3::of(corners)?))
        })
        .filter(|(_, bounds)| overlap(bounds, near))
        .collect();
    // Sweep and prune along x (Cohen et al., "I-COLLIDE", 1995): only boxes whose spans meet are
    // compared, without a second tree.
    boxes.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x).then(a.0.cmp(&b.0)));
    let corners = |face: u32| mesh.corners(face as usize).map(|corner| corner.as_dvec3());
    let hits = task.map_chunks(&boxes, FACES, |chunk, part| {
        (chunk * FACES..).zip(part).any(|(at, (face, bounds))| {
            boxes[at + 1..]
                .iter()
                .take_while(|(_, other)| other.min.x <= bounds.max.x)
                .any(|(other, others)| {
                    shells.of_face[*face as usize] == shells.of_face[*other as usize]
                        && overlap(bounds, others)
                        && crossing(corners(*face), corners(*other))
                            .is_some_and(|stretch| reaches(stretch, near))
                })
        })
    })?;
    Ok(hits.contains(&true))
}

fn overlap(a: &Box3, b: &Box3) -> bool {
    a.min.cmple(b.max).all() && b.min.cmple(a.max).all()
}

/// The stretch along which two triangles pass through each other, by the intervals each cuts out
/// of the line their planes share (Möller, "A Fast Triangle-Triangle Intersection Test", 1997),
/// chosen because it gives the stretch itself and needs no case for a shared corner: there both
/// intervals start at that corner, and overlap only if the triangles cross beyond it. `None` for
/// triangles that are apart, only touch, lie in one plane or reach no deeper than [`FOLD_MM`].
fn crossing(a: [DVec3; 3], b: [DVec3; 3]) -> Option<[DVec3; 2]> {
    let normal = |[p, q, r]: [DVec3; 3]| (q - p).cross(r - p).try_normalize();
    let (na, nb) = (normal(a)?, normal(b)?);
    let along = na.cross(nb).try_normalize()?;
    let a_heights = a.map(|corner| nb.dot(corner - b[0]));
    let b_heights = b.map(|corner| na.dot(corner - a[0]));
    let straddles = |heights: [f64; 3]| {
        heights.iter().any(|&height| height > FOLD_MM)
            && heights.iter().any(|&height| height < -FOLD_MM)
    };
    if !straddles(a_heights) || !straddles(b_heights) {
        return None;
    }
    // The ends of what a triangle has in the other's plane, as places along the shared line.
    let span = |triangle: [DVec3; 3], heights: [f64; 3]| {
        let mut span = [f64::INFINITY, f64::NEG_INFINITY];
        let mut point = DVec3::ZERO;
        for i in 0..3 {
            let j = (i + 1) % 3;
            let (p, q) = (heights[i], heights[j]);
            let met = if p.abs() <= CROSSING_MM {
                triangle[i]
            } else if (p > CROSSING_MM && q < -CROSSING_MM) || (p < -CROSSING_MM && q > CROSSING_MM)
            {
                triangle[i].lerp(triangle[j], p / (p - q))
            } else {
                continue;
            };
            let place = along.dot(met);
            span = [span[0].min(place), span[1].max(place)];
            point = met;
        }
        (span, point)
    };
    let ((first, on_line), (second, _)) = (span(a, a_heights), span(b, b_heights));
    let (low, high) = (first[0].max(second[0]), first[1].min(second[1]));
    if high - low <= CROSSING_MM {
        return None;
    }
    let at = |place: f64| on_line + along * (place - along.dot(on_line));
    Some([at(low), at(high)])
}

/// Whether the straight stretch between the two points has a point in `near`: the slab test (Kay
/// and Kajiya, "Ray Tracing Complex Scenes", 1986).
fn reaches([from, to]: [DVec3; 2], near: &Box3) -> bool {
    let step = to - from;
    let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
    for axis in 0..3 {
        if step[axis] == 0.0 {
            if from[axis] < near.min[axis] || from[axis] > near.max[axis] {
                return false;
            }
            continue;
        }
        let low = (near.min[axis] - from[axis]) / step[axis];
        let high = (near.max[axis] - from[axis]) / step[axis];
        enter = enter.max(low.min(high));
        leave = leave.min(low.max(high));
    }
    enter <= leave
}
