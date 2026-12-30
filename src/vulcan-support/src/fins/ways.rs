// SPDX-License-Identifier: AGPL-3.0-only
//! Where along a line a wall can come down to the plate, and how that is cut into pieces.
//!
//! The line is looked at every 0.5 mm, with an upright beam as wide as the wall: as a trunk at its
//! top, widening to the thickness at the foot. Chosen because a fin must keep the distances of a
//! trunk, and the trunks' clearance test answers exactly that.

use glam::{Vec2, Vec3};

use super::lay::JUMP_MM;
use super::{Busy, CHANNEL_MM, LONGEST_PIECE_MM, Stretch, foot};
use crate::clear::{Beam, clear};
use crate::groups::SupportType;
use crate::placed::Placed;

/// How far apart the points of a line are looked at, millimetres.
const STEP_MM: f32 = 0.5;

/// Two ends of a line this near are one place.
pub(super) const CLOSED_MM: f32 = 1e-3;

/// What the points of a line are asked against.
struct Ground<'a> {
    size: &'a SupportType,
    busy: &'a Busy,
    placed: &'a Placed<'a>,
}

impl Ground<'_> {
    /// The point of the surface over `at` that a wall under it would hold.
    fn over(&self, at: Vec3) -> Option<Vec3> {
        let hit = self.placed.raycast(at.truncate().extend(0.0), Vec3::Z)?;
        (hit.normal.z < 0.0 && (hit.point.z - at.z).abs() <= JUMP_MM)
            .then(|| at.truncate().extend(hit.point.z))
    }

    /// Whether a wall `foot_mm` thick at the foot can stand under `top`.
    fn stands(&self, top: Vec3, foot_mm: f32) -> bool {
        let foot = top.truncate().extend(0.0);
        let half_mm = self.size.trunk_mm / 2.0;
        let beam = Beam {
            from: foot,
            to: foot.with_z((top.z - self.size.head_mm).max(0.0)),
            from_radius_mm: foot_mm / 2.0,
            to_radius_mm: half_mm,
        };
        let beside_sticks = self.busy.sticks.iter().all(|stick| {
            let apart = segments_apart([foot, top], [stick.from, stick.to]);
            apart - stick.radius_mm - half_mm >= self.size.distance_mm
        });
        let beside_walls = self.busy.walls.iter().all(|wall| {
            let apart = point_apart(top.truncate(), wall.from, wall.to);
            apart - wall.half_mm - half_mm >= CHANNEL_MM
        });
        beside_sticks
            && beside_walls
            && clear(self.placed, &beam.with_clearance(self.size.distance_mm))
    }

    /// Whether the model stays [`CHANNEL_MM`] from a wall that ends at `end`, going on the way
    /// from `before` to it.
    fn open_past(&self, before: Vec3, end: Vec3) -> bool {
        let radius_mm = CHANNEL_MM / 2.0;
        let way = (end - before).truncate().normalize_or_zero();
        let ahead = (end.truncate() + way * radius_mm).extend(0.0);
        // Under the head, so that the surface the wall holds is not met on its way down.
        let height = (end.z - self.size.head_mm - radius_mm).max(0.0);
        let beam = Beam {
            from: ahead,
            to: ahead.with_z(height),
            from_radius_mm: radius_mm,
            to_radius_mm: radius_mm,
        };
        clear(self.placed, &beam)
    }

    /// `run` without the ends that are nearer the model along the line than [`CHANNEL_MM`].
    fn trimmed<'r>(&self, mut run: &'r [Vec3]) -> &'r [Vec3] {
        while let [first, second, ..] = *run
            && !self.open_past(second, first)
        {
            run = &run[1..];
        }
        while let [.., before, last] = *run
            && !self.open_past(before, last)
        {
            run = &run[..run.len() - 1];
        }
        run
    }
}

/// How far `point` is from the segment `from`..`to`.
fn point_apart(point: Vec2, from: Vec2, to: Vec2) -> f32 {
    let way = to - from;
    let share = (point - from).dot(way) / way.length_squared().max(f32::MIN_POSITIVE);
    point.distance(from + way * share.clamp(0.0, 1.0))
}

/// How far apart two segments are, by Ericson's closest points of two segments (*Real-Time
/// Collision Detection*, 5.1.9), chosen for being exact and short.
pub(super) fn segments_apart([a0, a1]: [Vec3; 2], [b0, b1]: [Vec3; 2]) -> f32 {
    let (u, v, between) = (a1 - a0, b1 - b0, a0 - b0);
    let (uu, vv, vb) = (u.length_squared(), v.length_squared(), v.dot(between));
    let share = |value: f32, of: f32| {
        if of > f32::EPSILON {
            (value / of).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let (uv, ub) = (u.dot(v), u.dot(between));
    let first = share(uv * vb - ub * vv, uu * vv - uv * uv);
    let t = share(uv * first + vb, vv);
    let s = share(uv * t - ub, uu);
    (a0 + u * s).distance(b0 + v * t)
}

/// The points of `line` with none more than [`STEP_MM`] from the next.
fn walked(line: &[Vec3]) -> Vec<Vec3> {
    let mut points: Vec<Vec3> = line.first().copied().into_iter().collect();
    for pair in line.windows(2) {
        let steps = (pair[0].distance(pair[1]) / STEP_MM - 1e-3).ceil().max(1.0) as usize;
        points.extend((1..=steps).map(|step| pair[0].lerp(pair[1], step as f32 / steps as f32)));
    }
    points
}

/// How far apart two points are seen from above, millimetres.
fn level(one: Vec3, two: Vec3) -> f32 {
    one.truncate().distance(two.truncate())
}

/// The part of `run` from `from` to `to` mm along it, seen from above.
fn part(run: &[Vec3], from: f32, to: f32) -> Vec<Vec3> {
    let mut points = Vec::new();
    let mut gone = 0.0;
    for pair in run.windows(2) {
        let step = level(pair[0], pair[1]);
        let at = |far: f32| pair[0].lerp(pair[1], ((far - gone) / step).clamp(0.0, 1.0));
        if step > 0.0 && gone + step > from && gone < to {
            if points.is_empty() {
                points.push(at(from));
            }
            points.push(at(to));
        }
        gone += step;
    }
    points
}

/// How long the line through `run` is, seen from above, so that a slope takes nothing from the
/// openings cut out of it.
fn length(run: &[Vec3]) -> f32 {
    run.windows(2).map(|pair| level(pair[0], pair[1])).sum()
}

/// The unbroken runs of the places a wall can stand, `stands` answering for each of `points`,
/// each run at least [`CHANNEL_MM`] along the line from the one before it. With `closed` the last
/// point is followed by the first.
fn runs(points: &[Vec3], stands: &[Option<Vec3>], closed: bool) -> Vec<Vec<Vec3>> {
    let mut runs = Vec::new();
    let mut run: Vec<Vec3> = Vec::new();
    // Where along the line the last wall ends, and how far the walk has come.
    let mut end = f32::NEG_INFINITY;
    if closed && let (Some(&first), Some(&last)) = (points.first(), points.last()) {
        let whole = length(points) + level(last, first);
        if let Some(at) = stands.iter().rposition(Option::is_some) {
            end = length(&points[..=at]) - whole;
        }
    }
    let mut gone = 0.0;
    for (at, &next) in stands.iter().enumerate() {
        if at > 0 {
            gone += level(points[at - 1], points[at]);
        }
        let broken = match (run.last(), next) {
            (Some(last), Some(next)) => (next.z - last.z).abs() > JUMP_MM,
            (_, next) => next.is_none(),
        };
        if broken {
            runs.push(std::mem::take(&mut run));
        }
        // Rounding of the steps asks for no point more.
        run.extend(next.filter(|_| !run.is_empty() || gone - end >= CHANNEL_MM - 1e-3));
        // A lone point makes no wall, so no opening is kept from it.
        if run.len() > 1 {
            end = gone;
        }
    }
    runs.push(run);
    runs.retain(|run| run.len() > 1);
    runs
}

pub(super) fn stretches(
    line: &[Vec3],
    size: &SupportType,
    shortest_mm: f32,
    busy: &Busy,
    placed: &Placed<'_>,
) -> Vec<Stretch> {
    let ground = Ground { size, busy, placed };
    let mut points = walked(line);
    let closed = points.len() > 2 && points[0].distance(points[points.len() - 1]) <= CLOSED_MM;
    if closed {
        points.pop();
    }
    let tops: Vec<Option<Vec3>> = points.iter().map(|&at| ground.over(at)).collect();
    let tall = tops
        .iter()
        .flatten()
        .fold(0.0, |tall: f32, top| tall.max(top.z));
    let foot_mm = foot::thickness_mm(size, tall);
    let mut stands: Vec<Option<Vec3>> = tops
        .into_iter()
        .map(|top| top.filter(|&top| ground.stands(top, foot_mm)))
        .collect();
    // A ring is walked from a place where no wall stands, so that no run is cut at its seam.
    let mut round = false;
    if closed {
        match stands.iter().position(Option::is_none) {
            Some(open) => {
                stands.rotate_left(open);
                points.rotate_left(open);
            }
            None => round = true,
        }
    }
    let mut runs = runs(&points, &stands, closed && !round);

    let mut pieces = Vec::new();
    let longest = LONGEST_PIECE_MM + CHANNEL_MM;
    if round && let [run] = &mut runs[..] {
        // As many openings as pieces, two at the least.
        run.extend(run.first().copied());
        let whole = length(run);
        let count = (whole / longest).ceil().max(2.0);
        let share = whole / count;
        pieces.extend((0..count as usize).map(|at| {
            let from = at as f32 * share;
            part(run, from, from + share - CHANNEL_MM)
        }));
    } else {
        for run in &runs {
            let run = ground.trimmed(run);
            // One opening fewer than pieces.
            let whole = length(run) + CHANNEL_MM;
            let count = (whole / longest).ceil().max(1.0);
            let share = whole / count;
            pieces.extend((0..count as usize).map(|at| {
                let from = at as f32 * share;
                part(run, from, from + share - CHANNEL_MM)
            }));
        }
    }
    pieces
        .into_iter()
        .filter(|points| length(points) >= shortest_mm)
        .map(|points| Stretch { points })
        .collect()
}
