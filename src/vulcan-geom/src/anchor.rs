// SPDX-License-Identifier: AGPL-3.0-only
//! Finding a place on a surface again after the triangles have changed: the nearest point of the
//! surface the place was put on, which faces nearly the same way.

use glam::DVec3;

use crate::surface::SurfaceTree;
use crate::{Mesh, Spot};

#[cfg(test)]
mod tests;

/// How far from a place the surface it is found on may be, mm on the plate.
pub const REACH_MM: f64 = 0.5;

/// How far a face may be turned from the direction of a place that is found on it, degrees.
pub const FACING_DEG: f64 = 30.0;

/// Up to how far from where it was put a place counts as held, mm.
pub const HELD_MM: f64 = 0.05;

/// How a place fared when it was looked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnchorState {
    /// It is where it was put.
    Held,
    /// It is found, this far from where it was put.
    Moved {
        /// The distance, mm on the plate.
        by_mm: f32,
    },
    /// Its surface has nothing within reach that faces as it does.
    Lost,
    /// Of the places of one stroke, some are found and some are lost.
    Partly,
}

/// One mesh to look on, in imported coordinates.
#[derive(Debug, Clone, Copy)]
pub struct Surface<'a> {
    /// The mesh.
    pub mesh: &'a Mesh,
    /// The tree over the triangles of `mesh`.
    pub tree: &'a SurfaceTree,
}

/// Where a place was found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    /// The surface it is on, an index into the surfaces looked on.
    pub body: usize,
    /// The triangle it is on, an index into the faces of that mesh.
    pub face: u32,
    /// The point of the surface, in imported coordinates.
    pub spot: Spot,
    /// How far the point is from where the place was put, mm on the plate.
    pub off_mm: f64,
}

/// The nearest point to `spot` on a face of `bodies` that has the spot's number, at most
/// [`REACH_MM`] away and turned at most [`FACING_DEG`] from the way the spot faces. `size` takes
/// imported coordinates to millimetres on the plate, axis by axis; no axis of it is zero. The
/// directions are compared in imported coordinates, and under an uneven size the point is the
/// nearest there.
pub fn find(bodies: &[Surface<'_>], spot: &Spot, size: DVec3) -> Option<Found> {
    let size = size.abs();
    // As far as the reach goes in imported coordinates along the axis that is scaled least.
    let reach = REACH_MM / size.min_element();
    bodies
        .iter()
        .enumerate()
        .filter_map(|(body, surface)| {
            let hit = surface.tree.nearest(
                surface.mesh,
                spot.at,
                reach,
                Some(spot.facing),
                Some(spot.origin),
            )?;
            let off_mm = ((hit.at - spot.at) * size).length();
            (off_mm <= REACH_MM).then_some(Found {
                body,
                face: hit.face,
                spot: Spot {
                    at: hit.at,
                    facing: hit.normal,
                    origin: hit.origin,
                },
                off_mm,
            })
        })
        .min_by(|a, b| a.off_mm.total_cmp(&b.off_mm))
}

/// How the place that was looked for fared.
pub fn state(found: Option<&Found>) -> AnchorState {
    match found {
        None => AnchorState::Lost,
        Some(found) if found.off_mm > HELD_MM => AnchorState::Moved {
            by_mm: found.off_mm as f32,
        },
        Some(_) => AnchorState::Held,
    }
}
