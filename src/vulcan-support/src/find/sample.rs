// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Where supports go on one piece of a layer.

use glam::Vec2;
use vulcan_geom::Buckets;
use vulcan_geom::hull::flat_hull;

use super::field::Field;

/// How near a point inside a piece may stand to one already taken, as a share of the
/// spacing: the radius a support holds over.
const FILL_REACH: (i32, i32) = (3, 4);

/// How many steps of the grid that fills the lattice's gaps make one spacing.
const FILL_STEPS: i32 = 4;

/// How thin a part of a piece is to be a toe whose end is held, as a share of the spacing: a
/// third, so a toe under two thirds of a spacing wide, which the lattice can step over.
const END_SHARE: i32 = 3;

/// How far the outline has to turn at a point for it to be a corner, as a cosine: 45
/// degrees, which a square has and a circle wider than a few arms does not.
const CORNER_TURN_COS: f32 = 0.707;

/// How far a place of a piece that supports are spread over, `spacing_mm` apart, can be from the
/// nearest of them, millimetres. The check for overhangs takes this as the reach of a support, so
/// that what supports as far apart as the rules put them leave between them counts as held.
///
/// Each point of the grid that fills the gaps is nearer to a support than `FILL_REACH` of the
/// spacing, and a place between those points is at most half a diagonal of the grid from one.
pub fn widest_reach_mm(spacing_mm: f32) -> f32 {
    let filled = FILL_REACH.0 as f32 / FILL_REACH.1 as f32;
    let between = std::f32::consts::FRAC_1_SQRT_2 / FILL_STEPS as f32;
    spacing_mm * (filled + between)
}

/// Where supports go on one unsupported piece, as cells: corners, outline, then a grid-anchored
/// lattice so layers agree; `room` is `inset` cells in, a narrow piece uses its own; never empty.
///
/// Source: Encrust. The outline comes first because a part peels there first. Inside it every
/// other row of the lattice is shifted by half a step, which leaves no point farther than 5/8 of
/// a spacing from the lattice against 0.71 for a square grid.
pub(super) fn sample_piece(piece: &Field, room: &Field, inset: i32, spacing: i32) -> Vec<[i32; 2]> {
    let spacing = spacing.max(1);
    let (clear, narrow) = standing_room(piece, room, inset);
    let mut taken = Thinning::new(spacing);
    let mut points = Vec::new();

    for part in [&clear, &narrow] {
        let rim = part.rim();
        for point in corners(&rim, spacing).into_iter().chain(cells_of(&rim)) {
            if taken.take(point, spacing) {
                points.push(point);
            }
        }
    }

    let fill = (spacing * FILL_REACH.0 / FILL_REACH.1).max(1);
    // The staggered lattice first, then one of a quarter of its step into the gaps the
    // outline's supports opened in it: fine enough that no place is left a spacing away.
    for part in [&clear, &narrow] {
        let inside = lattice_of(part, spacing)
            .into_iter()
            .chain(fill_of(part, spacing));
        for point in inside {
            if taken.take(point, fill) {
                points.push(point);
            }
        }
    }
    if points.len() == 1 {
        let room = if clear.is_empty() { &narrow } else { &clear };
        return middle_of(room).into_iter().collect();
    }
    points
}

/// Where supports go on one piece that is held all over: those of [`sample_piece`], and one at
/// each end that [`sample_ends`] finds with none close to it.
pub(super) fn sample_whole(piece: &Field, room: &Field, inset: i32, spacing: i32) -> Vec<[i32; 2]> {
    let mut cells = sample_piece(piece, room, inset, spacing);
    // The end of a toe is held unless a spot stands close to it, not only within the spacing.
    let reach = end_reach(spacing);
    for end in sample_ends(piece, room, inset, spacing) {
        let near =
            |cell: &[i32; 2]| (cell[0] - end[0]).pow(2) + (cell[1] - end[1]).pow(2) < reach.pow(2);
        if !cells.iter().any(near) {
            cells.push(end);
        }
    }
    cells
}

/// How far a support at a toe's end holds, in cells, for a piece sampled `spacing` apart: what
/// [`sample_ends`] counts as thin is under twice this wide.
pub(super) fn end_reach(spacing: i32) -> i32 {
    (spacing / END_SHARE).max(1)
}

/// The end of each toe or spike of one unsupported piece, as cells: a part narrower than twice
/// [`end_reach`], whose end a support at its root holds only as a lever.
pub(super) fn sample_ends(piece: &Field, room: &Field, inset: i32, spacing: i32) -> Vec<[i32; 2]> {
    let (clear, narrow) = standing_room(piece, room, inset);
    ends(piece, &clear.with(&narrow), end_reach(spacing.max(1)))
}

/// The ends of `piece`'s parts narrower than twice `reach`, sticking out 1.5 `reach` past it opened
/// by `reach`, each at its `standing` cell furthest from the piece's middle.
fn ends(piece: &Field, standing: &Field, reach: i32) -> Vec<[i32; 2]> {
    let body = piece.shrunk(reach);
    let Some(middle) = middle_of(piece).filter(|_| !body.is_empty()) else {
        return Vec::new();
    };
    let distance =
        |[x, y]: [i32; 2]| i64::from(x - middle[0]).pow(2) + i64::from(y - middle[1]).pow(2);
    let out = piece.uncarried_by(&body, reach * 3 / 2);
    out.without(&out.without(standing))
        .pieces()
        .iter()
        .filter_map(|toe| cells_of(toe).max_by_key(|cell| distance(*cell)))
        .collect()
}

/// The cell of `field` nearest the mean of its cells, or `None` for an empty one.
pub(super) fn middle_of(field: &Field) -> Option<[i32; 2]> {
    let (mut sum, mut count) = ([0i64; 2], 0i64);
    for [x, y] in cells_of(field) {
        sum[0] += i64::from(x);
        sum[1] += i64::from(y);
        count += 1;
    }
    let mean = sum.map(|total| total as f32 / count.max(1) as f32);
    let distance = |[x, y]: [i32; 2]| (x as f32 - mean[0]).powi(2) + (y as f32 - mean[1]).powi(2);
    cells_of(field).min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
}

/// Where supports go on the rim of one unsupported piece, as cells `spacing` apart: `room` is
/// the layer pulled `inset` cells in from its outline, and a part too narrow for that is held on
/// its own rim.
pub(super) fn sample_rim(piece: &Field, room: &Field, inset: i32, spacing: i32) -> Vec<[i32; 2]> {
    let spacing = spacing.max(1);
    let (_, narrow) = standing_room(piece, room, inset);
    let outline = room.rim();
    let rim = piece.without(&piece.without(&outline)).with(&narrow.rim());
    let mut taken = Thinning::new(spacing);
    corners(&rim, spacing)
        .into_iter()
        .chain(cells_of(&rim))
        .filter(|point| taken.take(*point, spacing))
        .collect()
}

/// The cells of `piece` inside `room`, and the cells of it further than a head's width
/// from any of those: what is too narrow for a head to stand clear of the outline.
fn standing_room(piece: &Field, room: &Field, inset: i32) -> (Field, Field) {
    if inset <= 0 {
        return (piece.clone(), Field::default());
    }
    let clear = piece.without(&piece.without(room));
    // Twice the inset, because a square corner is 1.41 of it from the room inside it and
    // is not a narrow place.
    let narrow = piece.uncarried_by(&clear, 2 * inset);
    (clear, narrow)
}

/// The cells taken so far, in buckets one spacing across, so that asking whether a cell is too
/// close to one of them reads nine buckets rather than the whole list.
struct Thinning(Buckets<[i32; 2]>);

impl Thinning {
    fn new(spacing: i32) -> Self {
        Self(Buckets::new(spacing as f32))
    }

    /// Takes `point` unless it is inside `reach` of anything already taken, and answers
    /// whether it did. `reach` is no more than the spacing the buckets were made for.
    fn take(&mut self, point: [i32; 2], reach: i32) -> bool {
        let at = Vec2::new(point[0] as f32, point[1] as f32);
        let reach = i64::from(reach) * i64::from(reach);
        let crowded = self.0.around(at).any(|other| {
            let dx = i64::from(other[0] - point[0]);
            let dy = i64::from(other[1] - point[1]);
            dx * dx + dy * dy < reach
        });
        if !crowded {
            self.0.insert(at, point);
        }
        !crowded
    }
}

/// Every cell of `field`, bottom row first and left to right along it.
fn cells_of(field: &Field) -> impl Iterator<Item = [i32; 2]> + '_ {
    field.rows().flat_map(|(y, spans)| {
        spans
            .iter()
            .flat_map(move |span| (span.x0..span.x1).map(move |x| [x, y]))
    })
}

/// The lattice points inside the piece. Every other row is offset half a step, which
/// covers the same ground with fewer supports than a square grid does.
fn lattice_of(piece: &Field, spacing: i32) -> Vec<[i32; 2]> {
    let mut points = Vec::new();
    for (y, spans) in piece.rows() {
        if y.rem_euclid(spacing) != 0 {
            continue;
        }
        let shift = if (y / spacing).rem_euclid(2) == 0 {
            0
        } else {
            spacing / 2
        };
        for span in spans {
            let first = (span.x0 - shift).div_euclid(spacing) * spacing + shift;
            let mut x = if first < span.x0 {
                first + spacing
            } else {
                first
            };
            while x < span.x1 {
                points.push([x, y]);
                x += spacing;
            }
        }
    }
    points
}

/// The cells inside the piece on a square grid of a quarter of the spacing, anchored to
/// the grid's origin like the lattice it fills the gaps of.
fn fill_of(piece: &Field, spacing: i32) -> Vec<[i32; 2]> {
    // Every fourth one falls on the lattice's own step, whatever the spacing divides by.
    let quarter = |count: i32| (count * spacing).div_euclid(FILL_STEPS);
    let first_from = |cell: i32| {
        let count = (cell * FILL_STEPS).div_euclid(spacing);
        if quarter(count) < cell {
            count + 1
        } else {
            count
        }
    };

    let mut points = Vec::new();
    for (y, spans) in piece.rows() {
        if quarter(first_from(y)) != y {
            continue;
        }
        for span in spans {
            let mut count = first_from(span.x0);
            while quarter(count) < span.x1 {
                points.push([quarter(count), y]);
                count += 1;
            }
        }
    }
    points
}

/// The corners of an outline: cells of its convex hull turning at least 45 degrees between arms
/// of a quarter of the spacing; a hull, since a ring or round rim turns too little for a corner.
fn corners(rim: &Field, spacing: i32) -> Vec<[i32; 2]> {
    let ends: Vec<Vec2> = rim
        .rows()
        .filter_map(|(y, spans)| Some((y, spans.first()?.x0, spans.last()?.x1 - 1)))
        .flat_map(|(y, low, high)| {
            [
                Vec2::new(low as f32, y as f32),
                Vec2::new(high as f32, y as f32),
            ]
        })
        .collect();
    // The hull's corners are kept where they are still cells of the outline after rounding.
    let hull: Vec<Vec2> = flat_hull(&ends)
        .into_iter()
        .map(Vec2::round)
        .filter(|point| ends.contains(point))
        .collect();

    let arm = (spacing / 4).max(3) as f32;
    (0..hull.len())
        .filter(|&at| {
            let before = hull[at] - arm_end(&hull, at, arm, hull.len() - 1);
            let after = arm_end(&hull, at, arm, 1) - hull[at];
            before.dot(after) <= CORNER_TURN_COS * before.length() * after.length()
        })
        .map(|at| [hull[at].x as i32, hull[at].y as i32])
        .collect()
}

/// The hull vertex at least `arm` away from `hull[at]`, walking `step` vertices at a time
/// round it; the furthest one reached when the whole hull is shorter than that.
fn arm_end(hull: &[Vec2], at: usize, arm: f32, step: usize) -> Vec2 {
    let mut end = at;
    for _ in 1..hull.len() {
        end = (end + step) % hull.len();
        if (hull[end] - hull[at]).length() >= arm {
            break;
        }
    }
    hull[end]
}
