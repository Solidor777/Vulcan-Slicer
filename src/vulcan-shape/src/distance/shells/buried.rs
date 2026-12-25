// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Leaving out the faces of a shell that lie inside another one.

use glam::{DVec3, Vec3};
use vulcan_geom::{Box3, Mesh};
use vulcan_task::{Cancelled, TaskContext};

use super::{STAND_OFF, diagonal, is_closed, joined, signed_volume};
use crate::distance::par_ranges;
use crate::distance::scatter::{Triangle, triangle};
use crate::distance::winding::Winding;

/// The faces one piece of the parallel loop takes.
const PIECE: usize = 1024;

/// How far a corner is drawn toward its face's centroid before it is asked, so it asks of
/// the face and not of the edge it shares with another.
const INTO_THE_FACE: f32 = 0.1;

/// The `pieces` that `bounding` marks, joined, less every face a closed bounding piece holds.
/// A face is left out only when all of it is held, as far as its middle and corners tell.
pub(super) fn unburied(
    pieces: &[Mesh],
    bounding: &[bool],
    task: &TaskContext,
) -> Result<Mesh, Cancelled> {
    let bounds: Vec<Option<Box3>> = pieces
        .iter()
        .zip(bounding)
        .map(|(piece, bounds)| piece.bounds().filter(|_| *bounds))
        .collect();
    let met = meeting(&bounds);
    let mut closed = Vec::with_capacity(pieces.len());
    let mut burying = Vec::with_capacity(pieces.len());
    for (piece, met) in pieces.iter().zip(&met) {
        task.check()?;
        let volume = (!met.is_empty() && is_closed(piece)).then(|| signed_volume(piece));
        closed.push(volume);
        burying.push(match volume {
            Some(volume) if volume > 0.0 => Some(Winding::build(piece, task)?),
            _ => None,
        });
    }

    let mut kept = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        let Some(own) = bounds[index] else {
            continue;
        };
        let others: Vec<Other<'_>> = met[index]
            .iter()
            .filter_map(|other| Some((bounds[*other]?, &pieces[*other], burying[*other].as_ref()?)))
            .collect();
        // A shell wound inward is the wall of a void the model already has: nothing buries it.
        let hollow = closed[index].is_some_and(|volume| volume < 0.0);
        if hollow || others.is_empty() {
            kept.push(piece.clone());
            continue;
        }
        let stand_off = diagonal(&own.min, &own.max) * STAND_OFF;
        let faces = par_ranges(task, piece.faces.len(), PIECE, |faces| {
            faces
                .filter(|&face| !is_buried(piece, face, &others, stand_off))
                .map(|face| piece.faces[face])
                .collect()
        })?;
        kept.push(Mesh::new(piece.vertices.clone(), faces));
    }
    Ok(joined(&kept))
}

/// For each of `bounds`, the others it meets, found by a sweep along x rather than by
/// testing every pair.
fn meeting(bounds: &[Option<Box3>]) -> Vec<Vec<usize>> {
    let mut order: Vec<(usize, Box3)> = bounds
        .iter()
        .enumerate()
        .filter_map(|(index, bounds)| Some((index, (*bounds)?)))
        .collect();
    order.sort_unstable_by(|one, other| one.1.min.x.total_cmp(&other.1.min.x));
    let mut met = vec![Vec::new(); bounds.len()];
    for (at, (one, own)) in order.iter().enumerate() {
        for (other, theirs) in order[at + 1..]
            .iter()
            .take_while(|(_, theirs)| theirs.min.x <= own.max.x)
        {
            if own.min.cmple(theirs.max).all() && theirs.min.cmple(own.max).all() {
                met[*one].push(*other);
                met[*other].push(*one);
            }
        }
    }
    met
}

/// A closed piece of the surface another's box meets: its box, its faces and its winding number.
type Other<'a> = (Box3, &'a Mesh, &'a Winding);

/// Whether face `face` of `piece` has `others` just outside its middle and each corner:
/// standing off it, a face laid against another body's is read as buried in it.
fn is_buried(piece: &Mesh, face: usize, others: &[Other<'_>], stand_off: f32) -> bool {
    let corners = triangle(piece, face);
    let Some(normal) = corners.normal_unnormalized().try_normalize() else {
        return false;
    };
    let Triangle { a, b, c } = corners;
    let middle = (a + b + c) / 3.0;
    let inside = |at: Vec3| {
        let at = at + normal * stand_off;
        let point: DVec3 = at.as_dvec3();
        let held: f32 = others
            .iter()
            .filter(|(bounds, _, _)| bounds.min.cmple(point).all() && point.cmple(bounds.max).all())
            .map(|(_, mesh, winding)| winding.at(mesh, at))
            .sum();
        held > 0.5
    };
    inside(middle)
        && [a, b, c]
            .iter()
            .all(|corner| inside(corner.lerp(middle, INTO_THE_FACE)))
}
