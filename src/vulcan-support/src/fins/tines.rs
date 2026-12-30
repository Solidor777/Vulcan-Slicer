// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 gittrahan
// Translated from support-fins (MIT)
//! The tines that hold the model over the edge of a fin: where they stand and their shells.
//!
//! Source: `emitPins` of support-fins, the upright pins for resin, each checked against the model before
//! it is placed. Chosen because a resin print needs its supports joined to it; the pins are
//! round here, as the tips of the other supports are.

use glam::{Vec2, Vec3};
use vulcan_geom::Mesh;

use super::Station;
use super::contact::{along, left_of, position_along, thickness};
use crate::clear::turns;
use crate::groups::SupportType;
use crate::placed::Placed;
use crate::profile::SIDES;

/// How far a tine is sunk into the wall under it, millimetres.
const SUNK_MM: f32 = 0.2;

/// How much farther than the model over the sides of the edge a point of a tine may meet it,
/// millimetres.
const REACH_MM: f32 = 0.3;

/// How far under the lowest point of the model over its rim a tine is as narrow as at the model,
/// millimetres.
const NECK_UNDER_MM: f32 = 0.05;

/// The points of a tine's rim that are asked for the model over them.
const RIM_LOOKS: usize = 8;

/// How much farther in than its width a tine at an end is set, so that rounding leaves it inside,
/// millimetres.
const INSET_MORE_MM: f32 = 0.01;

/// How far apart the places are that a tine is tried at when it cannot stand, millimetres.
const SHIFT_STEP_MM: f32 = 0.25;

/// The segment of `at`, the distances of the stations, that `far` lies on, and the share of it,
/// going on straight past either end.
fn segment(at: &[f32], far: f32) -> (usize, f32) {
    let index = at
        .partition_point(|&station| station <= far)
        .clamp(1, at.len() - 1)
        - 1;
    let long = (at[index + 1] - at[index]).max(f32::MIN_POSITIVE);
    (index, (far - at[index]) / long)
}

/// The level place and the edge's height and way to the left, `far` mm along the stations.
fn on_edge(stations: &[Station], tops: &[Vec3], at: &[f32], far: f32) -> (Vec3, Vec2) {
    let (index, share) = segment(at, far);
    let here = stations[index].top.lerp(stations[index + 1].top, share);
    let left = left_of(tops, index)
        .lerp(left_of(tops, index + 1), share.clamp(0.0, 1.0))
        .normalize_or_zero();
    (here, left)
}

/// The height of the higher of the model's surfaces over the two sides of the edge, `far` mm
/// along the stations.
fn over_sides(stations: &[Station], at: &[f32], far: f32) -> f32 {
    let (index, share) = segment(at, far);
    [0, 1]
        .map(|side| {
            let (from, to) = (stations[index].sides[side], stations[index + 1].sides[side]);
            from.z + (to.z - from.z) * share
        })
        .into_iter()
        .fold(f32::NEG_INFINITY, f32::max)
}

/// Where the model is over the middle of a tine at `here`, when rays from the edge meet it
/// within reach from there and from every point of the rim, and it is thick enough to be bitten.
/// The reach goes to `over`, the height of the model over the sides of the edge there: across a
/// slope the edge stays the gap under the lower side, so the tine is longer than the gap.
fn meets(size: &SupportType, here: Vec3, over: f32, placed: &Placed<'_>) -> Option<Vec3> {
    let radius_mm = size.tip_mm / 2.0;
    let up = |off: Vec2| {
        let from = here + off.extend(0.0);
        let hit = placed.raycast_within(from, Vec3::Z, over - here.z + REACH_MM)?;
        (thickness(placed, hit.point) >= 2.0 * size.tip_depth_mm).then_some(hit.point)
    };
    let middle = up(Vec2::ZERO)?;
    turns(RIM_LOOKS)
        .all(|turn| up(turn * radius_mm).is_some())
        .then_some(middle)
}

/// Where the tines of a piece with `stations` meet the model: at both ends and between them at
/// equal distances of at most `apart_mm`, each moved along the edge by up to half that distance
/// where it cannot stand, and left out where it cannot stand at all. No tine reaches past an end of
/// the edge, so that it takes nothing from the opening there.
pub(super) fn place(
    stations: &[Station],
    size: &SupportType,
    apart_mm: f32,
    placed: &Placed<'_>,
) -> Vec<Vec3> {
    let tops: Vec<Vec3> = stations.iter().map(|station| station.top).collect();
    let at = along(&tops);
    let long = at[at.len() - 1];
    // Rounding of the length asks for no tine more.
    let count = (long / apart_mm - 1e-3).ceil().max(1.0);
    let share = long / count;
    let shifts = (share / 2.0 / SHIFT_STEP_MM).floor() as usize;
    (0..=count as usize)
        .filter_map(|tine| {
            let wanted = tine as f32 * share;
            std::iter::once(0.0)
                .chain((1..=shifts).flat_map(|step| {
                    let by = step as f32 * SHIFT_STEP_MM;
                    [by, -by]
                }))
                .map(|by| wanted + by)
                .filter(|far| (0.0..=long).contains(far))
                .find_map(|far| {
                    let stand = |far: f32| {
                        let (here, _) = on_edge(stations, &tops, &at, far);
                        let tine = meets(size, here, over_sides(stations, &at, far), placed)?;
                        let wide_mm = Cone::of(stations, &tops, &at, size, tine).wide_mm;
                        let room_mm = far.min(long - far);
                        Some((tine, wide_mm, wide_mm <= room_mm + 1e-3))
                    };
                    let (tine, wide_mm, fits) = stand(far)?;
                    if fits {
                        return Some(tine);
                    }
                    // Moved in from the end by its own width.
                    let inset = (wide_mm + INSET_MORE_MM).min(long / 2.0);
                    let (tine, _, fits) = stand(far.clamp(inset, long - inset))?;
                    fits.then_some(tine)
                })
        })
        .collect()
}

/// The measures of the cone of one tine.
struct Cone {
    /// The way round it and the height of the model over each corner of its rim.
    rim: Vec<(Vec2, f32)>,
    /// The height of its lowest ring.
    bottom: f32,
    /// The height from which it is as narrow as at the model.
    neck: f32,
    /// Its radius at the bottom, its widest.
    wide_mm: f32,
}

impl Cone {
    /// The cone of the tine that meets the model at `tine`, over the edge of `stations`, whose
    /// middles are `tops` and lie `at` along it.
    fn of(stations: &[Station], tops: &[Vec3], at: &[f32], size: &SupportType, tine: Vec3) -> Cone {
        let far = position_along(tops, tine.truncate());
        let (edge, left) = on_edge(stations, tops, at, far);
        let ahead = -left.perp();
        let radius_mm = size.tip_mm / 2.0;
        // The model over a point of the rim, from its surface at the sides of the stations.
        let over = |turn: Vec2| {
            let off = turn * radius_mm;
            let (index, share) = segment(at, far + off.dot(ahead));
            let [left_z, right_z] = [0, 1].map(|side| {
                let (from, to) = (stations[index].sides[side], stations[index + 1].sides[side]);
                from.z + (to.z - from.z) * share
            });
            let across = off.dot(left) / radius_mm;
            right_z + (left_z - right_z) * (across + 1.0) / 2.0
        };
        let rim: Vec<(Vec2, f32)> = turns(SIDES as usize)
            .map(|turn| (turn, over(turn)))
            .collect();
        let bottom = edge.z - SUNK_MM;
        let lowest = rim.iter().map(|&(_, z)| z).fold(tine.z, f32::min);
        let neck = (lowest - NECK_UNDER_MM).max(bottom + SUNK_MM / 2.0);
        let slope = (size.trunk_mm - size.tip_mm) / 2.0 / size.head_mm;
        Cone {
            rim,
            bottom,
            neck,
            wide_mm: radius_mm + slope * (neck - bottom),
        }
    }
}

/// The radius at its bottom of the cone of the tine that meets the model at `tine`.
pub(super) fn widest_mm(stations: &[Station], size: &SupportType, tine: Vec3) -> f32 {
    let tops: Vec<Vec3> = stations.iter().map(|station| station.top).collect();
    Cone::of(stations, &tops, &along(&tops), size, tine).wide_mm
}

/// Adds to `mesh` the cone of the tine that meets the model at `tine`: round and upright, as wide
/// as the tip at the model, widening down to the edge as the head of a support does, sunk into
/// the edge and into the model.
pub(super) fn cone(mesh: &mut Mesh, stations: &[Station], size: &SupportType, tine: Vec3) {
    let tops: Vec<Vec3> = stations.iter().map(|station| station.top).collect();
    let at = along(&tops);
    let Cone {
        rim,
        bottom,
        neck,
        wide_mm,
    } = Cone::of(stations, &tops, &at, size, tine);
    let radius_mm = size.tip_mm / 2.0;

    let middle = tine.truncate();
    let sides = SIDES;
    let first = mesh.vertices.len() as u32;
    mesh.vertices.extend(
        rim.iter()
            .map(|&(turn, _)| (middle + turn * wide_mm).extend(bottom)),
    );
    mesh.vertices.extend(
        rim.iter()
            .map(|&(turn, _)| (middle + turn * radius_mm).extend(neck)),
    );
    mesh.vertices.extend(
        rim.iter()
            .map(|&(turn, z)| (middle + turn * radius_mm).extend(z + size.tip_depth_mm)),
    );
    let low_middle = mesh.vertices.len() as u32;
    mesh.vertices.push(middle.extend(bottom));
    mesh.vertices
        .push(middle.extend(tine.z + size.tip_depth_mm));
    for side in 0..sides {
        let next = (side + 1) % sides;
        for ring in 0..2 {
            let low = first + ring * sides;
            let high = low + sides;
            mesh.faces.push([low + side, low + next, high + next]);
            mesh.faces.push([low + side, high + next, high + side]);
        }
        mesh.faces.push([low_middle, first + next, first + side]);
        let top = first + 2 * sides;
        mesh.faces.push([low_middle + 1, top + side, top + next]);
    }
}
