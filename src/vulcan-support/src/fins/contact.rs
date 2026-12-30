// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 gittrahan
// Translated from support-fins (MIT)
//! The edge of a fin: the heights its stations take from the model's surface.
//!
//! With tines the edge stays the gap under the surface, by the passes of `lowerSag` and
//! `settleTop` of support-fins. Chosen because a straight edge between two stations can otherwise
//! pass nearer a curved or sloped underside than the gap. Without tines the edge lies in the model
//! and joins it.

use glam::{Vec2, Vec3};

use super::Station;
use super::lay::JUMP_MM;
use crate::column::{MIN_PILLAR_HEIGHT_MM, SURFACE_EPSILON_MM};
use crate::groups::SupportType;
use crate::placed::Placed;

/// How often the passes that lower the edge go over it.
const PASSES: usize = 3;

/// How far apart the edge is compared with the surface between two stations, millimetres.
const SETTLE_STEP_MM: f32 = 0.25;

/// An excess of the edge over the surface under this is rounding, millimetres.
const NOISE_MM: f32 = 1e-4;

/// The level unit vector to the left of the line through `points` at point `at`.
pub(super) fn left_of(points: &[Vec3], at: usize) -> Vec2 {
    let before = points[at.saturating_sub(1)];
    let after = points[(at + 1).min(points.len() - 1)];
    (after - before).truncate().normalize_or_zero().perp()
}

/// How far along the line through `points`, seen from above, each of them lies, millimetres.
pub(super) fn along(points: &[Vec3]) -> Vec<f32> {
    let mut gone = 0.0;
    let mut at = vec![0.0];
    for pair in points.windows(2) {
        gone += pair[0].truncate().distance(pair[1].truncate());
        at.push(gone);
    }
    at
}

/// How far along the line through `points`, seen from above, the place on it nearest to `at`
/// lies, millimetres.
pub(super) fn position_along(points: &[Vec3], at: Vec2) -> f32 {
    let mut best = (f32::INFINITY, 0.0);
    let mut gone = 0.0;
    for pair in points.windows(2) {
        let (from, to) = (pair[0].truncate(), pair[1].truncate());
        let way = to - from;
        let share = (at - from).dot(way) / way.length_squared().max(f32::MIN_POSITIVE);
        let share = share.clamp(0.0, 1.0);
        let apart = at.distance(from + way * share);
        if apart < best.0 {
            best = (apart, gone + way.length() * share);
        }
        gone += way.length();
    }
    best.1
}

/// The heights of the two corners of the edge at `station`: level with its middle under tines,
/// else as far over the surface on each side as the middle is over the surface between them.
pub(super) fn corner_heights(station: &Station, tines: bool) -> [f32; 2] {
    if tines {
        return [station.top.z; 2];
    }
    let [left, right] = station.sides.map(|side| side.z);
    let bite = station.top.z - (left + right) / 2.0;
    [left + bite, right + bite]
}

/// The lowest surface over the plate at `at`, when it is the one at the height `near`.
fn surface(placed: &Placed<'_>, at: Vec2, near: f32) -> Option<f32> {
    let hit = placed.raycast(at.extend(0.0), Vec3::Z)?;
    ((hit.point.z - near).abs() <= JUMP_MM).then_some(hit.point.z)
}

/// How thick the model is over its surface at `at`, millimetres.
pub(super) fn thickness(placed: &Placed<'_>, at: Vec3) -> f32 {
    placed
        .raycast(at + Vec3::Z * SURFACE_EPSILON_MM, Vec3::Z)
        .map_or(f32::INFINITY, |hit| hit.distance + SURFACE_EPSILON_MM)
}

/// Lowers both ends of each segment of the edge whose middle passes over the surface.
fn lower_sag(points: &[Vec3], heights: &mut [f32], placed: &Placed<'_>) {
    for _ in 0..PASSES {
        let mut moved = false;
        for at in 0..points.len() - 1 {
            let middle = points[at].lerp(points[at + 1], 0.5);
            let Some(under) = surface(placed, middle.truncate(), middle.z) else {
                continue;
            };
            let over = (heights[at] + heights[at + 1]) / 2.0 - under;
            if over > NOISE_MM {
                heights[at] -= over;
                heights[at + 1] -= over;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// Lowers each station by the most the edge of the segments at it passes over the surface within
/// `half_mm` to either side.
fn settle_top(points: &[Vec3], heights: &mut [f32], half_mm: f32, placed: &Placed<'_>) {
    for _ in 0..PASSES {
        let mut drop = vec![0.0f32; points.len()];
        for at in 0..points.len() - 1 {
            let (from, to) = (points[at], points[at + 1]);
            let way = (to - from).truncate();
            let across = way.normalize_or_zero().perp();
            let steps = (way.length() / SETTLE_STEP_MM).ceil().max(1.0) as usize;
            for step in 0..=steps {
                let share = step as f32 / steps as f32;
                let here = from.lerp(to, share);
                let height = heights[at] + (heights[at + 1] - heights[at]) * share;
                let end = if share < 0.5 { at } else { at + 1 };
                for off in [-half_mm, 0.0, half_mm] {
                    let beside = here.truncate() + across * off;
                    if let Some(under) = surface(placed, beside, here.z) {
                        drop[end] = drop[end].max(height - under);
                    }
                }
            }
        }
        if drop.iter().all(|&drop| drop <= NOISE_MM) {
            break;
        }
        for (height, drop) in heights.iter_mut().zip(drop) {
            *height -= drop;
        }
    }
}

/// The heights of the surface the edge under tines keeps the gap to, at each of `points`.
fn kept_heights(points: &[Vec3], half_mm: f32, placed: &Placed<'_>) -> Vec<f32> {
    // The lowest of the surface across the edge and beside it, never along the line: the edge
    // is straight between stations, and the two passes after this one see to that.
    let mut heights: Vec<f32> = (0..points.len())
        .map(|at| {
            let across = left_of(points, at) * half_mm;
            let here = points[at];
            [-across, across]
                .into_iter()
                .filter_map(|off| surface(placed, here.truncate() + off, here.z))
                .fold(here.z, f32::min)
        })
        .collect();
    lower_sag(points, &mut heights, placed);
    settle_top(points, &mut heights, half_mm, placed);
    heights
}

/// The station at each of `points`, which lie on the surface; `None` where the wall would have
/// no height over its foot.
pub(super) fn stations(
    points: &[Vec3],
    size: &SupportType,
    placed: &Placed<'_>,
) -> Vec<Option<Station>> {
    let kept = size
        .tines
        .then(|| kept_heights(points, size.trunk_mm / 2.0, placed));
    let lowest = size.foot_height_mm + MIN_PILLAR_HEIGHT_MM;
    points
        .iter()
        .enumerate()
        .map(|(at, &middle)| {
            let left = left_of(points, at) * (size.tip_mm / 2.0);
            // The model's surface over each place, where the ray to it does not slip past.
            let [left, over, right] = [left, Vec2::ZERO, -left].map(|off| {
                let beside = middle.truncate() + off;
                surface(placed, beside, middle.z).map(|z| beside.extend(z))
            });
            // The ends of a line lie between the points that were looked at, off a curved surface.
            let on = over.map_or(middle.z, |over| over.z);
            let flat = |found: Option<Vec3>, way: f32| {
                found.unwrap_or_else(|| {
                    let off = left_of(points, at) * (way * size.tip_mm / 2.0);
                    (middle.truncate() + off).extend(on)
                })
            };
            let sides = [flat(left, 1.0), flat(right, -1.0)];
            let height = match &kept {
                Some(kept) => kept[at] - size.gap_mm,
                None => {
                    let thinnest = [left, over, right]
                        .into_iter()
                        .flatten()
                        .map(|on| thickness(placed, on))
                        .fold(f32::INFINITY, f32::min);
                    let bite = size.tip_depth_mm.min(thinnest / 2.0);
                    let mean = (sides[0].z + sides[1].z) / 2.0;
                    // Over a ridge the straight edge is raised until its middle is in too.
                    mean.max(on) + bite
                }
            };
            let station = Station {
                sides,
                top: middle.truncate().extend(height),
            };
            corner_heights(&station, size.tines)
                .into_iter()
                .all(|corner| corner > lowest)
                .then_some(station)
        })
        .collect()
}
