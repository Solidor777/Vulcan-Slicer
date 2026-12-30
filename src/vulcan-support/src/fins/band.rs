// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 gittrahan
// Translated from support-fins (MIT)
//! The line along the middle of a strip: its cells are numbered by how far along the strip they
//! lie, and the line goes through the middle of each two millimetres of them.
//!
//! Source: `layout` of support-fins, distances over the cells by breadth first search from one end.
//! Chosen because it follows a strip that bends, as a ring or a lip does, where a straight row
//! cannot.

use std::collections::{BTreeMap, VecDeque};

use glam::{DVec2, Vec3};

use super::lay::{Key, Patch, Shape, centre, longer_side, run, straight_strip};

/// The cells of a strip fall, by their distance, into slices this long, millimetres.
const SLICE_MM: f64 = 2.0;

/// The two ends of a trace this near each other close a ring, millimetres.
const RING_ENDS_MM: f64 = 6.0;

/// A strip whose middle stays within this of one straight line gets that line, millimetres.
const STRAIGHT_MM: f64 = 0.6;

/// The distance of each cell reached, in the order reached.
type Distances = Vec<(Key, f64)>;

/// How far each cell of `patch` is from `seed`, going from cell to cell up to two cells apart and
/// never onto a cell of the sorted `skip`.
fn spread(patch: &Patch, seed: Key, skip: &[Key]) -> Distances {
    let mut far: BTreeMap<Key, f64> = BTreeMap::from([(seed, 0.0)]);
    let mut order = vec![(seed, 0.0)];
    let mut queue = VecDeque::from([(seed, 0.0)]);
    while let Some(((row, column), from)) = queue.pop_front() {
        for dr in -2i32..=2 {
            for dc in -2i32..=2 {
                let next = (row + dr, column + dc);
                let step = f64::from(dr * dr + dc * dc).sqrt();
                if step > 2.3
                    || !patch.cells.contains_key(&next)
                    || far.contains_key(&next)
                    || skip.binary_search(&next).is_ok()
                {
                    continue;
                }
                far.insert(next, from + step);
                order.push((next, from + step));
                queue.push_back((next, from + step));
            }
        }
    }
    order
}

/// The first of the cells that are farthest; `distances` holds at least the seed.
fn farthest(distances: &Distances) -> Key {
    let mut best = distances[0];
    for &next in &distances[1..] {
        if next.1 > best.1 {
            best = next;
        }
    }
    best.0
}

/// The distance of each cell of `patch` from one of its ends, never across a disc of `gap` mm
/// round a cell, which cuts a ring open. `None` when there is no cell outside the disc.
fn distances(patch: &Patch, gap: f64) -> Option<Distances> {
    let first = *patch.cells.keys().next()?;
    let end = farthest(&spread(patch, first, &[]));
    let from_end = |key: Key| centre(key).distance(centre(end));
    let cut: Vec<Key> = patch
        .cells
        .keys()
        .copied()
        .filter(|&key| from_end(key) <= gap)
        .collect();
    let near = patch
        .cells
        .keys()
        .copied()
        .filter(|key| cut.binary_search(key).is_err())
        .min_by(|&a, &b| from_end(a).total_cmp(&from_end(b)))?;
    let other = farthest(&spread(patch, near, &cut));
    let found = spread(patch, other, &cut);
    // A small gap that the two ends do not meet across is no gap in the strip.
    if gap <= 2.0 && from_end(farthest(&found)) > RING_ENDS_MM {
        return Some(spread(patch, end, &[]));
    }
    Some(found)
}

/// The middles of the slices of `distances`, from the near end.
fn middles(distances: &Distances) -> Vec<DVec2> {
    let mut slices: BTreeMap<i64, (DVec2, f64)> = BTreeMap::new();
    for &(key, far) in distances {
        let slice = slices.entry((far / SLICE_MM).floor() as i64).or_default();
        slice.0 += centre(key);
        slice.1 += 1.0;
    }
    slices.values().map(|&(sum, count)| sum / count).collect()
}

/// `points`, or one straight line in their place where the strip `patch` runs straight: the middles
/// of cells alone zigzag. Where the cells make a straight strip, the line goes along its whole
/// middle. Another strip counts as straight when the middles stay near one line, those within
/// `half_width` mm of an end not asked: traced from a corner, they lie to one side.
fn straightened(points: Vec<DVec2>, patch: &Patch, half_width: u32) -> Vec<DVec2> {
    let [first, .., last] = points[..] else {
        return points;
    };
    let ends = if let Some(([from, to], _)) = straight_strip(patch) {
        // The line keeps the way the middles go.
        if (last - first).dot(to - from) < 0.0 {
            Some([to, from])
        } else {
            Some([from, to])
        }
    } else {
        let (middle, way) = longer_side(patch.cells.keys().copied());
        let onto = |at: DVec2| middle + way * (at - middle).dot(way);
        let aside = (f64::from(half_width) / SLICE_MM).ceil().max(1.0) as usize;
        let near = points.len() > 2 * aside
            && points[aside..points.len() - aside]
                .iter()
                .all(|&at| way.perp_dot(at - middle).abs() <= STRAIGHT_MM);
        near.then(|| [onto(first), onto(last)])
    };
    match ends {
        Some([from, to]) if from.distance(to) > 6.0 => vec![from, to],
        _ => points,
    }
}

/// The length of the line through `points`.
fn length(points: &[DVec2]) -> f64 {
    points
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum()
}

/// The place `far` mm along the line through `points`, at least two, going on straight past an end.
fn along(points: &[DVec2], far: f64) -> DVec2 {
    let mut gone = 0.0;
    let last = points.len() - 2;
    for (at, pair) in points.windows(2).enumerate() {
        let step = pair[0].distance(pair[1]);
        if far <= gone + step || at == last {
            return pair[0] + (pair[1] - pair[0]).normalize_or_zero() * (far - gone);
        }
        gone += step;
    }
    points[0]
}

/// The line through `points`, `past` mm longer at each end, as far as it stays on `patch`.
fn laid(patch: &Patch, points: &[DVec2], past: f64) -> Vec<Vec<Vec3>> {
    run(patch, length(points) + 2.0 * past, |far| {
        along(points, far - past)
    })
}

/// The lines along the middle of the strip `patch`, none when its middle is shorter than
/// `shortest` mm. A ring gets them all the way round.
pub(super) fn lines(patch: &Patch, shape: &Shape, shortest: f64) -> Vec<Vec<Vec3>> {
    // Across a ring the cut is wider than the strip, so that no way leads past it.
    let gap = if shape.holed {
        f64::from(shape.half_width) + 2.5
    } else {
        2.0
    };
    let Some(found) = distances(patch, gap) else {
        return Vec::new();
    };
    let points = middles(&found);
    if points.len() < 3 {
        return Vec::new();
    }
    let points = straightened(points, patch, shape.half_width);
    if length(&points) < shortest {
        return Vec::new();
    }
    if !shape.holed {
        return laid(patch, &points, SLICE_MM);
    }
    // The cells the cut kept out are traced by themselves.
    let mut reached: Vec<Key> = found.iter().map(|&(key, _)| key).collect();
    reached.sort_unstable();
    let rest = Patch {
        cells: patch
            .cells
            .iter()
            .filter(|(key, _)| reached.binary_search(key).is_err())
            .map(|(&key, &height)| (key, height))
            .collect(),
    };
    // Nothing is cut out of the rest: no cell is nearer than a negative distance.
    let mut across = distances(&rest, -1.0).map_or_else(Vec::new, |found| middles(&found));
    let (head, tail) = (points[0], points[points.len() - 1]);
    if let (Some(&from), Some(&to)) = (across.first(), across.last())
        && to.distance(tail) < from.distance(tail)
    {
        across.reverse();
    }
    let closes = across
        .first()
        .is_some_and(|from| from.distance(tail) <= RING_ENDS_MM)
        && across
            .last()
            .is_some_and(|to| to.distance(head) <= RING_ENDS_MM);
    if closes {
        let mut round = points;
        round.extend(across);
        round.push(head);
        return laid(patch, &round, 0.0);
    }
    let mut lines = laid(patch, &points, SLICE_MM);
    if across.len() > 1 {
        lines.extend(laid(patch, &across, SLICE_MM));
    }
    lines
}
