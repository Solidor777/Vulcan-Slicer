// SPDX-License-Identifier: AGPL-3.0-only
//! The edges of a layer picture, the distance from a point to an edge, the thin parts and the
//! shift that lays one set of edges on another. All places are in pixels; the centre of the first
//! pixel is at (0.5, 0.5).

use std::collections::HashMap;

use glam::{DMat2, DVec2, I64Vec2};

use crate::raster::LayerRuns;

/// A pixel above this grey is lit; an edge runs where the grey crosses it.
pub(super) const HALF: f64 = 127.5;

/// The farthest an edge is looked for, pixels. A point with no edge this near counts as this far.
pub(super) const REACH_PX: f64 = 50.0;

/// The side of one cell of [`Segments`], pixels.
const CELL_PX: f64 = 8.0;

/// The box round the lit pixels: the first column and row, then one past the last of each.
pub(super) fn lit_bounds(runs: &LayerRuns) -> Option<[I64Vec2; 2]> {
    let width = i64::from(runs.width());
    let mut bounds: Option<[I64Vec2; 2]> = None;
    let mut at = 0i64;
    for run in runs.runs() {
        let end = at + i64::from(run.length);
        if run.grey > 0 {
            let (first, last) = (at / width, (end - 1) / width);
            // A run that goes on into another row reaches both sides of the screen.
            let (left, right) = if first == last {
                (at % width, (end - 1) % width + 1)
            } else {
                (0, width)
            };
            let [low, high] = [I64Vec2::new(left, first), I64Vec2::new(right, last + 1)];
            bounds = Some(bounds.map_or([low, high], |[a, b]| [a.min(low), b.max(high)]));
        }
        at = end;
    }
    bounds
}

/// A part of a layer as one grey a pixel.
pub(super) struct Gray {
    /// The column and row of its first pixel.
    pub(super) origin: I64Vec2,
    pub(super) width: usize,
    pub(super) height: usize,
    greys: Vec<u8>,
}

impl Gray {
    /// The pixels of `runs` from `window[0]` to one before `window[1]`; dark off the layer.
    pub(super) fn new(runs: &LayerRuns, window: [I64Vec2; 2]) -> Gray {
        let [origin, end] = window;
        let [width, height] = (end - origin).to_array().map(|side| side.max(0) as usize);
        let mut greys = vec![0; width * height];
        let across = i64::from(runs.width());
        let mut at = 0i64;
        for run in runs.runs() {
            let stop = at + i64::from(run.length);
            let mut pixel = at;
            at = stop;
            if run.grey == 0 {
                continue;
            }
            while pixel < stop {
                let row = pixel / across;
                let next = stop.min((row + 1) * across);
                let y = row - origin.y;
                if y >= 0 && (y as usize) < height {
                    let column = |p: i64| (p - row * across - origin.x).clamp(0, width as i64);
                    let start = y as usize * width;
                    greys[start + column(pixel) as usize..start + column(next) as usize]
                        .fill(run.grey);
                }
                pixel = next;
            }
        }
        Gray {
            origin,
            width,
            height,
            greys,
        }
    }

    /// The grey of the pixel at column `x` and row `y` of the part.
    fn at(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return 0;
        }
        self.greys[y as usize * self.width + x as usize]
    }

    /// The grey at a place, taken between the four pixel centres round it.
    pub(super) fn sample(&self, place: DVec2) -> f64 {
        let from = place - self.origin.as_dvec2() - 0.5;
        let first = from.floor();
        let share = from - first;
        let [x, y] = first.as_i64vec2().to_array();
        let grey = |dx, dy| f64::from(self.at(x + dx, y + dy));
        let top = grey(0, 0) * (1.0 - share.x) + grey(1, 0) * share.x;
        let bottom = grey(0, 1) * (1.0 - share.x) + grey(1, 1) * share.x;
        top * (1.0 - share.y) + bottom * share.y
    }
}

/// The edges of a picture.
pub(super) struct Outline {
    /// Where the grey crosses the half along rows and columns, each with the centre of the lit
    /// pixel beside it.
    pub(super) points: Vec<[DVec2; 2]>,
    /// The lines that join those places.
    pub(super) lines: Vec<[DVec2; 2]>,
}

/// The edges of `gray`, whose outermost pixels are dark.
///
/// Source: marching squares, the plane case of Lorensen and Cline, "Marching cubes", 1987, with
/// the mean of the four corners deciding a saddle. Chosen because it gives the edge as lines, so
/// that a distance to it needs no guess at which crossing points are neighbours.
pub(super) fn outline(gray: &Gray) -> Outline {
    let mut outline = Outline {
        points: Vec::new(),
        lines: Vec::new(),
    };
    let lit = |grey: u8| f64::from(grey) > HALF;
    let first = gray.origin.as_dvec2() + 0.5;
    // Where the grey crosses the half between two neighbouring pixel centres.
    let cross = |a: DVec2, ga: u8, b: DVec2, gb: u8| {
        a.lerp(b, (HALF - f64::from(ga)) / (f64::from(gb) - f64::from(ga)))
    };
    for y in 0..gray.height.saturating_sub(1) {
        for x in 0..gray.width.saturating_sub(1) {
            let (x, y) = (x as i64, y as i64);
            let greys = [
                gray.at(x, y),
                gray.at(x + 1, y),
                gray.at(x + 1, y + 1),
                gray.at(x, y + 1),
            ];
            let inside = greys.map(lit);
            if inside == [inside[0]; 4] {
                continue;
            }
            let at = first + DVec2::new(x as f64, y as f64);
            let places = [at, at + DVec2::X, at + DVec2::ONE, at + DVec2::Y];
            // The crossings of the top, right, bottom and left side of the square.
            let sides: [Option<DVec2>; 4] = std::array::from_fn(|side| {
                let next = (side + 1) % 4;
                (inside[side] != inside[next])
                    .then(|| cross(places[side], greys[side], places[next], greys[next]))
            });
            // The top and left sides of the squares cover each pair of neighbours once.
            for (side, ends) in [(0, [0, 1]), (3, [3, 0])] {
                if let Some(point) = sides[side] {
                    let bright = if inside[ends[0]] { ends[0] } else { ends[1] };
                    outline.points.push([point, places[bright]]);
                }
            }
            match sides {
                [Some(top), Some(right), Some(bottom), Some(left)] => {
                    let mean = greys.iter().map(|&grey| f64::from(grey)).sum::<f64>() / 4.0;
                    if inside[0] == (mean > HALF) {
                        outline.lines.extend([[top, right], [bottom, left]]);
                    } else {
                        outline.lines.extend([[left, top], [right, bottom]]);
                    }
                }
                _ => {
                    let mut ends = sides.into_iter().flatten();
                    if let (Some(a), Some(b)) = (ends.next(), ends.next()) {
                        outline.lines.push([a, b]);
                    }
                }
            }
        }
    }
    outline
}

/// The nearest line to a point.
pub(super) struct Nearest {
    pub(super) distance: f64,
    /// The point of the line that is nearest.
    pub(super) foot: DVec2,
    /// The unit vector across the line.
    pub(super) normal: DVec2,
}

/// Lines in square cells, to find the nearest one to a point.
pub(super) struct Segments {
    lines: Vec<[DVec2; 2]>,
    cells: HashMap<I64Vec2, Vec<u32>>,
}

impl Segments {
    pub(super) fn new(lines: Vec<[DVec2; 2]>) -> Segments {
        let cell = |point: DVec2| (point / CELL_PX).floor().as_i64vec2();
        let mut cells: HashMap<I64Vec2, Vec<u32>> = HashMap::new();
        for (index, &[a, b]) in (0..).zip(&lines) {
            let (low, high) = (cell(a.min(b)), cell(a.max(b)));
            for y in low.y..=high.y {
                for x in low.x..=high.x {
                    cells.entry(I64Vec2::new(x, y)).or_default().push(index);
                }
            }
        }
        Segments { lines, cells }
    }

    /// The nearest line within `reach` of `point`.
    pub(super) fn nearest(&self, point: DVec2, reach: f64) -> Option<Nearest> {
        let centre = (point / CELL_PX).floor().as_i64vec2();
        let mut best: Option<Nearest> = None;
        let mut limit = reach;
        // Every point of ring `r` of cells is at least `r - 1` cells away.
        let mut ring = 0i64;
        while (ring - 1) as f64 * CELL_PX <= limit {
            for y in -ring..=ring {
                let step = if y.abs() == ring { 1 } else { 2 * ring };
                for x in (-ring..=ring).step_by(step.max(1) as usize) {
                    let Some(found) = self.cells.get(&(centre + I64Vec2::new(x, y))) else {
                        continue;
                    };
                    for &index in found {
                        let [a, b] = self.lines[index as usize];
                        let along = b - a;
                        let share = (point - a).dot(along) / along.length_squared().max(1e-30);
                        let foot = a + share.clamp(0.0, 1.0) * along;
                        let distance = point.distance(foot);
                        if distance <= limit {
                            limit = distance;
                            best = Some(Nearest {
                                distance,
                                foot,
                                normal: along.perp().normalize_or_zero(),
                            });
                        }
                    }
                }
            }
            ring += 1;
        }
        best
    }
}

/// The rows of a disc five pixels across, as the half width of each.
const DISC: [usize; 5] = [0, 2, 2, 2, 0];

/// The rows of a square five pixels across.
const SQUARE: [usize; 5] = [2; 5];

/// One bit a pixel.
struct Bits {
    width: usize,
    words: usize,
    bits: Vec<u64>,
}

impl Bits {
    fn of(gray: &Gray, set: impl Fn(u8) -> bool) -> Bits {
        let words = gray.width.div_ceil(64);
        let mut bits = vec![0; words * gray.height];
        for (y, row) in gray.greys.chunks(gray.width.max(1)).enumerate() {
            for (x, &grey) in row.iter().enumerate() {
                bits[y * words + x / 64] |= u64::from(set(grey)) << (x % 64);
            }
        }
        Bits {
            width: gray.width,
            words,
            bits,
        }
    }

    fn get(&self, x: i64, y: i64) -> bool {
        let inside = x >= 0 && y >= 0 && (x as usize) < self.width;
        inside
            && self
                .bits
                .get(y as usize * self.words + x as usize / 64)
                .is_some_and(|word| word >> (x % 64) & 1 == 1)
    }

    /// Erosion (`all`) or dilation by the shape whose rows have the half widths `shape`. Off the
    /// picture every bit is `outside`.
    fn morph(&self, shape: [usize; 5], all: bool, outside: bool) -> Bits {
        let rows = self.bits.len() / self.words.max(1);
        let fill = if outside { u64::MAX } else { 0 };
        let word = |y: i64, k: i64| {
            if y < 0 || y >= rows as i64 || k < 0 || k >= self.words as i64 {
                return fill;
            }
            let value = self.bits[y as usize * self.words + k as usize];
            let used = self.width - k as usize * 64;
            if used < 64 {
                value & !(u64::MAX << used) | fill << used
            } else {
                value
            }
        };
        let mut bits = vec![if all { u64::MAX } else { 0 }; self.bits.len()];
        for (at, out) in bits.iter_mut().enumerate() {
            let (y, k) = ((at / self.words) as i64, (at % self.words) as i64);
            for (dy, &half) in (-2..).zip(&shape) {
                let [left, here, right] = [-1, 0, 1].map(|dk| word(y + dy, k + dk));
                let mut row = here;
                for step in 1..=half {
                    let ahead = here >> step | right << (64 - step);
                    let behind = here << step | left >> (64 - step);
                    row = if all {
                        row & ahead & behind
                    } else {
                        row | ahead | behind
                    };
                }
                *out = if all { *out & row } else { *out | row };
            }
        }
        Bits {
            width: self.width,
            words: self.words,
            bits,
        }
    }
}

/// The pixels within two of a lit part, or of a dark gap, under five pixels wide.
pub(super) struct Thin {
    origin: I64Vec2,
    near: Bits,
}

impl Thin {
    /// Source: the morphological opening of Serra, "Image Analysis and Mathematical Morphology",
    /// 1982: what a disc cannot reach into is thinner than the disc.
    pub(super) fn new(gray: &Gray) -> Thin {
        let thin = |lit: bool| {
            let set = Bits::of(gray, |grey| (f64::from(grey) > HALF) == lit);
            // Off the picture is dark.
            let opened = set.morph(DISC, true, !lit).morph(DISC, false, false);
            let mut thin = set;
            for (word, open) in thin.bits.iter_mut().zip(opened.bits) {
                *word &= !open;
            }
            thin
        };
        let mut both = thin(true);
        for (word, dark) in both.bits.iter_mut().zip(thin(false).bits) {
            *word |= dark;
        }
        Thin {
            origin: gray.origin,
            near: both.morph(SQUARE, false, false),
        }
    }

    pub(super) fn holds(&self, place: DVec2) -> bool {
        let at = place.floor().as_i64vec2() - self.origin;
        self.near.get(at.x, at.y)
    }
}

/// The shift that lays each set of points on its lines, and the median distance that stays,
/// pixels.
///
/// Source: iterative closest point with the distance to the tangent line, Chen and Medioni,
/// "Object modelling by registration of multiple range images", 1992, for a shift alone. The
/// farthest fifth of the points is left out, and the rest weighted as Huber does, so that a part
/// that only one side has does not pull the shift.
pub(super) fn fit_shift(sets: &[(Vec<DVec2>, Segments)]) -> (DVec2, f64) {
    let centre = |points: &mut dyn Iterator<Item = DVec2>| {
        let (low, high) = points.fold(
            (DVec2::INFINITY, DVec2::NEG_INFINITY),
            |(low, high), point| (low.min(point), high.max(point)),
        );
        (low + high) / 2.0
    };
    let from = centre(&mut sets.iter().flat_map(|(points, _)| points.iter().copied()));
    let onto = centre(
        &mut sets
            .iter()
            .flat_map(|(_, lines)| lines.lines.iter().flatten().copied()),
    );
    let mut shift = onto - from;
    if !shift.is_finite() {
        return (DVec2::ZERO, 0.0);
    }
    let mut median = 0.0;
    for _ in 0..40 {
        let pairs: Vec<(DVec2, Nearest)> = sets
            .iter()
            .flat_map(|(points, lines)| {
                points.iter().filter_map(|&point| {
                    let moved = point + shift;
                    lines.nearest(moved, REACH_PX).map(|near| (moved, near))
                })
            })
            .collect();
        if pairs.is_empty() {
            break;
        }
        let mut distances: Vec<f64> = pairs.iter().map(|(_, near)| near.distance).collect();
        distances.sort_unstable_by(f64::total_cmp);
        median = distances[distances.len() / 2];
        let limit = distances[distances.len() * 4 / 5].max(1.0);
        let mut matrix = DMat2::ZERO;
        let mut right = DVec2::ZERO;
        for (moved, near) in pairs.iter().filter(|(_, near)| near.distance <= limit) {
            let off = near.normal.dot(*moved - near.foot);
            let weight = (0.3 / off.abs()).min(1.0);
            matrix +=
                DMat2::from_cols(near.normal * near.normal.x, near.normal * near.normal.y) * weight;
            right -= near.normal * off * weight;
        }
        // Lines that all run one way say nothing about the shift along them.
        matrix += DMat2::IDENTITY * 1e-9;
        let step = matrix.inverse() * right;
        shift += step;
        if step.length() < 1e-4 {
            break;
        }
    }
    (shift, median)
}
