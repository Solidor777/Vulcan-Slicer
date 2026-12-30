// SPDX-License-Identifier: AGPL-3.0-only
//! The foot of a fin: how thick its wall is at the bottom, the walls seen from above there, and
//! the strip it stands on without a raft.

use glam::Vec3;
use vulcan_geom::Mesh;

use super::contact::left_of;
use super::wall::ribbon;
use super::ways::segments_apart;
use super::{CHANNEL_MM, Fin, Piece, Station, Wall};
use crate::groups::{Group, SupportType};

/// How many times its thickness at the foot a fin stands tall before it grows thicker: the rule
/// of the trunks, whose slenderer columns buckle on the peel.
const SLENDERNESS: f32 = 15.0;

/// The walls of `piece` at its foot, seen from above.
pub(super) fn walls(piece: &Piece) -> impl Iterator<Item = Wall> + '_ {
    piece.stations.windows(2).map(|pair| Wall {
        from: pair[0].top.truncate(),
        to: pair[1].top.truncate(),
        half_mm: piece.foot_mm / 2.0,
    })
}

/// How near the middles of two pieces come, seen from above, millimetres.
fn apart(one: &Piece, two: &Piece) -> f32 {
    walls(one)
        .flat_map(|a| {
            walls(two).map(move |b| {
                segments_apart(
                    [a.from.extend(0.0), a.to.extend(0.0)],
                    [b.from.extend(0.0), b.to.extend(0.0)],
                )
            })
        })
        .fold(f32::INFINITY, f32::min)
}

/// The thickness at the foot of a wall of the sizes `size` whose edge is `tall` mm up.
pub(super) fn thickness_mm(size: &SupportType, tall: f32) -> f32 {
    (tall / SLENDERNESS)
        .min(size.widest_trunk_mm)
        .max(size.trunk_mm)
}

/// The corners, seen from above, of the part of a wall `half_mm` thick to each side between the
/// stations `at` and the one after it.
fn outline(tops: &[Vec3], at: usize, half_mm: f32) -> [Vec3; 4] {
    let [from, to] = [at, at + 1].map(|at| {
        let left = left_of(tops, at) * half_mm;
        let middle = tops[at].truncate();
        [(middle + left).extend(0.0), (middle - left).extend(0.0)]
    });
    [from[0], from[1], to[1], to[0]]
}

/// Whether the end of a wall with the edge `tops`, its first two points, leaves the channel free
/// to each of `pieces`, all `half_mm` thick to each side.
fn end_is_open(tops: &[Vec3], pieces: &[Piece], half_mm: f32) -> bool {
    let end = outline(tops, 0, half_mm);
    let edges = |of: [Vec3; 4]| (0..4).map(move |at| [of[at], of[(at + 1) % 4]]);
    // No part of a wall reaches this far from the station it starts at.
    let reach_mm = CHANNEL_MM + 2.0 * half_mm + 1.0;
    pieces.iter().all(|piece| {
        let other: Vec<Vec3> = piece.stations.iter().map(|station| station.top).collect();
        (0..other.len().saturating_sub(1))
            .filter(|&at| other[at].truncate().distance(tops[0].truncate()) < reach_mm)
            .all(|at| {
                edges(outline(&other, at, half_mm))
                    .all(|one| edges(end).all(|two| segments_apart(one, two) >= CHANNEL_MM))
            })
    })
}

/// `stations` without those at either end that bring the wall nearer than the channel to one of
/// `pieces`, seen from above, both walls `foot_mm` thick. A line that bends at an opening brings
/// the corners of the two ends nearer than their distance along it.
pub(super) fn clear_of<'s>(
    stations: &'s [Station],
    pieces: &[Piece],
    foot_mm: f32,
) -> &'s [Station] {
    let half_mm = foot_mm / 2.0;
    let mut tops: Vec<Vec3> = stations.iter().map(|station| station.top).collect();
    let mut from = 0;
    while from + 1 < tops.len() && !end_is_open(&tops[from..], pieces, half_mm) {
        from += 1;
    }
    tops.reverse();
    let mut after = 0;
    while after + 1 < tops.len() - from && !end_is_open(&tops[after..], pieces, half_mm) {
        after += 1;
    }
    &stations[from..stations.len() - after]
}

/// Gives each piece of `fins` the thickness at the foot its height asks for, then thins the walls
/// of two fins that leave less than the channel between them.
pub(super) fn settle(fins: &mut [Fin], groups: &[Group]) {
    let size = |fin: &Fin| &groups[usize::from(fin.group)].size;
    for fin in &mut *fins {
        let size = size(fin);
        for piece in &mut fin.pieces {
            let tall = piece
                .stations
                .iter()
                .map(|station| station.top.z)
                .fold(0.0, f32::max);
            piece.foot_mm = thickness_mm(size, tall);
        }
    }
    for at in 1..fins.len() {
        let (before, rest) = fins.split_at_mut(at);
        let two = &mut rest[0];
        for one in before {
            let least = [size(one).trunk_mm, size(two).trunk_mm];
            for a in &mut one.pieces {
                for b in &mut two.pieces {
                    thin(a, b, least);
                }
            }
        }
    }
}

/// Takes the same from the feet of `one` and `two` until the channel is free between them, neither
/// going under its `least`; what one cannot give the other does.
fn thin(one: &mut Piece, two: &mut Piece, least: [f32; 2]) {
    let short = CHANNEL_MM - (apart(one, two) - (one.foot_mm + two.foot_mm) / 2.0);
    if short <= 0.0 {
        return;
    }
    // Half the sum of the widths has to fall by what is short.
    let can = [one.foot_mm - least[0], two.foot_mm - least[1]];
    let from_one = short.max(2.0 * short - can[1]).min(can[0]);
    let from_two = (2.0 * short - from_one).min(can[1]);
    one.foot_mm -= from_one;
    two.foot_mm -= from_two;
}

/// Adds to `mesh` the strip on the plate under `piece`, as wide and as high as a foot.
pub(super) fn strip(mesh: &mut Mesh, piece: &Piece, size: &SupportType) {
    let tops: Vec<Vec3> = piece.stations.iter().map(|station| station.top).collect();
    let rings: Vec<[Vec3; 4]> = (0..tops.len())
        .map(|at| {
            let left = left_of(&tops, at) * (size.foot_mm / 2.0);
            let middle = tops[at].truncate();
            [
                (middle + left).extend(size.foot_height_mm),
                (middle + left).extend(0.0),
                (middle - left).extend(0.0),
                (middle - left).extend(size.foot_height_mm),
            ]
        })
        .collect();
    ribbon(mesh, &rings);
}
