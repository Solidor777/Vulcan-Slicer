// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 gittrahan
// Translated from support-fins (MIT)
//! The wall of a fin as a closed shell: a ring of corners at each station and a cap at each end.
//!
//! Source: `sweep` and `ribbon` of support-fins. Chosen because a shell
//! of its own for each piece is closed by construction, and slicing unites the shells.

use glam::Vec3;
use vulcan_geom::Mesh;

use super::Piece;
use super::contact::{corner_heights, left_of};
use crate::groups::SupportType;

/// `rings` with no corner going back along the line from the ring before it, seen from above: on
/// the inner side of a sharp bend the shell would otherwise fold through itself, and slicing leaves
/// out what is inside such a fold. A ring's middle is halfway between its first and last corner.
fn unfolded<const N: usize>(rings: &[[Vec3; N]]) -> Vec<[Vec3; N]> {
    let middle = |ring: &[Vec3; N]| (ring[0] + ring[N - 1]).truncate() / 2.0;
    let mut kept = rings.to_vec();
    for at in 1..kept.len() {
        let way = middle(&rings[at]) - middle(&rings[at - 1]);
        let (done, rest) = kept.split_at_mut(at);
        for (corner, &before) in rest[0].iter_mut().zip(&done[at - 1]) {
            if (*corner - before).truncate().dot(way) < 0.0 {
                *corner = before.truncate().extend(corner.z);
            }
        }
    }
    kept
}

/// Adds to `mesh` the closed shell through `rings`, each running from the top left down to the
/// left, across to the right and up, as seen going along the line.
pub(super) fn ribbon<const N: usize>(mesh: &mut Mesh, rings: &[[Vec3; N]]) {
    let first = mesh.vertices.len() as u32;
    mesh.vertices.extend(unfolded(rings).iter().flatten());
    let sides = N as u32;
    let last = first + (rings.len() as u32 - 1) * sides;
    for ring in (first..last).step_by(N) {
        let after = ring + sides;
        for corner in 0..sides {
            let next = (corner + 1) % sides;
            mesh.faces.push([ring + corner, after + next, ring + next]);
            mesh.faces
                .push([ring + corner, after + corner, after + next]);
        }
    }
    for corner in 1..sides - 1 {
        mesh.faces.push([first, first + corner, first + corner + 1]);
        mesh.faces.push([last, last + corner + 1, last + corner]);
    }
}

/// Adds to `mesh` the wall of `piece` from its edge down to `bottom_mm`: it widens from the tip
/// to the trunk over the length of a head, and from there evenly towards the piece's thickness at
/// the foot, which it has at the height of the plate.
pub(super) fn wall(mesh: &mut Mesh, piece: &Piece, size: &SupportType, bottom_mm: f32) {
    let tops: Vec<Vec3> = piece.stations.iter().map(|station| station.top).collect();
    let tip_mm = size.tip_mm / 2.0;
    let trunk_mm = size.trunk_mm / 2.0;
    let rings: Vec<[Vec3; 6]> = piece
        .stations
        .iter()
        .enumerate()
        .map(|(at, station)| {
            let left = left_of(&tops, at);
            let middle = station.top.truncate();
            let [top, neck, bottom] = {
                let corners = corner_heights(station, size.tines);
                let side = |corner: f32, way: f32| {
                    let beside = |off_mm: f32, z: f32| (middle + left * (way * off_mm)).extend(z);
                    let narrowing = |z: f32| {
                        tip_mm + (trunk_mm - tip_mm) * ((corner - z) / size.head_mm).min(1.0)
                    };
                    let (neck, neck_mm, foot_mm) = if corner - bottom_mm > size.head_mm {
                        let neck = corner - size.head_mm;
                        // Widening down to the plate and not to the raft, the wall stays inside
                        // the cone its room was tested with, whatever the raft's thickness.
                        let share = (neck - bottom_mm) / neck;
                        let foot_mm = trunk_mm + (piece.foot_mm / 2.0 - trunk_mm) * share;
                        (neck, trunk_mm, foot_mm)
                    } else {
                        let half = (corner + bottom_mm) / 2.0;
                        (half, narrowing(half), narrowing(bottom_mm))
                    };
                    [
                        beside(tip_mm, corner),
                        beside(neck_mm, neck),
                        beside(foot_mm, bottom_mm),
                    ]
                };
                let (left_side, right_side) = (side(corners[0], 1.0), side(corners[1], -1.0));
                [0, 1, 2].map(|level| [left_side[level], right_side[level]])
            };
            [top[0], neck[0], bottom[0], bottom[1], neck[1], top[1]]
        })
        .collect();
    ribbon(mesh, &rings);
}
