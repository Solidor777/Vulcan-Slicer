// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! Parts of held pieces that reach too far past the layer below.
//!
//! Source: UVtools' overhang detection, which takes what a layer cures beyond the layer below,
//! erodes that difference from all sides and keeps the areas left that are large enough, so a
//! part counts where it is wide. Vulcan measures from the layer below instead: what lies farther
//! than a reach from it counts, however narrow. The reach is a length, so that it holds on every
//! screen, and it is measured between squares of whole pixels, which costs runs and no picture.
//! Round the tip of a support the reach is the caller's, as wide as what the tips are spread by:
//! a flat underside prints on tips that stand apart, where from a wall it would sag.
//! The farthest spots are searched by bound and branch: the distance changes no faster than the
//! place does.

use std::cell::OnceCell;
use std::ops::Range;

use super::contact::shared_pixels;
use super::extent::{Cells, Extent, fewest};
use super::pieces::{Cured, Roots, join};

/// How far past the layer below a layer may reach, millimetres.
const REACH_MM: f64 = 1.5;
/// The least width and depth of the squares the reach is measured on, millimetres.
const SQUARE_MM: f64 = 0.1;
/// A smaller part beyond the reach is not worth naming, mm^2.
const MIN_OVERHANG_MM2: f64 = 0.01;

/// A part of the print that reaches too far past the layer below.
#[derive(Debug, Clone, PartialEq)]
pub struct Overhang {
    /// The layers it is on, counted from 0 at the lowest.
    pub layers: Range<u32>,
    /// The spot farthest from what holds it, millimetres from the screen's lower left corner.
    pub at_mm: [f64; 2],
    /// The layer of that spot.
    pub layer: u32,
    /// The area beyond the reach on its largest layer, square millimetres.
    pub area_mm2: f64,
    /// The cells it reaches into.
    pub extent: Extent,
}

/// Pixels `x0..x1` of a row, or squares of a row of squares.
type Run = (u32, u32, u32);

/// An overhang that the next layer may continue.
#[derive(Debug, Clone)]
struct Growing {
    first_layer: u32,
    /// Its area on each layer from the first, mm^2.
    areas_mm2: Vec<f64>,
    /// How far its farthest spot is from what holds it, millimetres.
    reach_mm: f64,
    at_mm: [f64; 2],
    /// The layer of that spot.
    at_layer: u32,
    extent: Extent,
    /// The cells of its last layer.
    top: Extent,
}

impl Growing {
    /// Makes two overhangs one.
    fn join(&mut self, mut other: Growing) {
        if other.first_layer < self.first_layer {
            std::mem::swap(self, &mut other);
        }
        let ahead = (other.first_layer - self.first_layer) as usize;
        let layers = self.areas_mm2.len().max(ahead + other.areas_mm2.len());
        self.areas_mm2.resize(layers, 0.0);
        for (area, more) in self.areas_mm2[ahead..].iter_mut().zip(&other.areas_mm2) {
            *area += more;
        }
        if other.reach_mm > self.reach_mm {
            self.reach_mm = other.reach_mm;
            (self.at_mm, self.at_layer) = (other.at_mm, other.at_layer);
        }
        self.extent.join(other.extent);
    }

    fn overhang(self) -> Overhang {
        Overhang {
            layers: self.first_layer..self.first_layer + self.areas_mm2.len() as u32,
            at_mm: self.at_mm,
            layer: self.at_layer,
            area_mm2: self.areas_mm2.into_iter().fold(0.0, f64::max),
            extent: self.extent,
        }
    }
}

/// The overhangs still growing and those that have ended.
#[derive(Debug, Clone)]
pub(super) struct Overhangs {
    cells: Cells,
    growing: Vec<Growing>,
    ended: Vec<Overhang>,
}

impl Overhangs {
    pub(super) fn new(cells: Cells) -> Overhangs {
        Overhangs {
            cells,
            growing: Vec::new(),
            ended: Vec::new(),
        }
    }

    /// Takes what layer `index` cures beyond the layer under it. Only the parts of pieces that
    /// are `held` count: the others are islands or specks. `pixel_mm` is the size of a pixel.
    pub(super) fn push(
        &mut self,
        index: u32,
        beyond: Beyond,
        held: impl Fn(u32) -> bool,
        pixel_mm: [f64; 2],
    ) {
        let mut parts = beyond.parts;
        parts.retain(|part| held(part.piece));
        let cells: Vec<Extent> = parts
            .iter()
            .map(|part| part.cells(self.cells, index))
            .collect();
        let cell_mm = [0, 1].map(|axis| f64::from(self.cells.px[axis]) * pixel_mm[axis]);
        // A part goes on from a part of the layer under it that it is this near to.
        let near_mm = REACH_MM + cell_mm[0].max(cell_mm[1]);
        let old = self.growing.len();
        let mut roots = Roots::new(old + parts.len());
        for (number, cells) in cells.iter().enumerate() {
            for (growing, overhang) in self.growing.iter().enumerate() {
                if near(&overhang.top, cells, cell_mm, near_mm) {
                    roots.union(growing, old + number);
                }
            }
        }

        let mut grown: Vec<Option<Growing>> = Vec::new();
        grown.resize_with(old + parts.len(), || None);
        for (number, overhang) in std::mem::take(&mut self.growing).into_iter().enumerate() {
            let root = roots.root(number);
            match &mut grown[root] {
                Some(first) => first.join(overhang),
                empty => *empty = Some(overhang),
            }
        }
        // What each overhang cures on this layer.
        let mut here: Vec<Vec<(&Part, Extent)>> = vec![Vec::new(); old + parts.len()];
        for (number, (part, cells)) in parts.iter().zip(cells).enumerate() {
            here[roots.root(old + number)].push((part, cells));
        }
        for (overhang, parts) in grown.into_iter().zip(here) {
            if parts.is_empty() {
                self.ended.extend(overhang.map(Growing::overhang));
                continue;
            }
            let mut overhang = overhang.unwrap_or_else(|| Growing {
                first_layer: index,
                areas_mm2: Vec::new(),
                reach_mm: 0.0,
                at_mm: [0.0; 2],
                at_layer: index,
                extent: Extent::new(self.cells),
                top: Extent::new(self.cells),
            });
            overhang
                .areas_mm2
                .resize((index - overhang.first_layer) as usize, 0.0);
            overhang
                .areas_mm2
                .push(parts.iter().map(|(part, _)| part.area_mm2).sum());
            overhang.top = Extent::new(self.cells);
            for (part, cells) in parts {
                if part.reach_mm > overhang.reach_mm {
                    overhang.reach_mm = part.reach_mm;
                    (overhang.at_mm, overhang.at_layer) = (part.at_mm, index);
                }
                overhang.top.join(cells);
                overhang.extent.add(index, part.runs.iter().copied());
            }
            self.growing.push(overhang);
        }
    }

    /// Every overhang, from the lowest first layer up.
    pub(super) fn found(mut self) -> Vec<Overhang> {
        self.ended
            .extend(self.growing.into_iter().map(Growing::overhang));
        self.ended.sort_by_key(|overhang| overhang.layers.start);
        self.ended
    }
}

/// Where supports touch the print, and how far round each such contact it is held.
///
/// A contact holds the layers that are near its height: those that a surface reaches which rises
/// by a layer in each reach, the steepest of which anything is listed at all.
#[derive(Debug, Clone, Default)]
pub struct Contacts {
    /// Millimetres from the screen's lower left corner, and above the plate.
    at_mm: Vec<[f64; 3]>,
    reach_mm: f64,
    /// How far above or below a contact a layer's middle may be for the contact to hold it.
    near_mm: f64,
}

impl Contacts {
    /// Contacts at `at_mm`, each millimetres from the screen's lower left corner and above the
    /// plate, that hold `reach_mm` round them, in layers `layer_mm` thick.
    pub fn new(at_mm: Vec<[f64; 3]>, reach_mm: f64, layer_mm: f64) -> Contacts {
        Contacts {
            at_mm,
            reach_mm,
            near_mm: layer_mm * (1.0 + reach_mm / REACH_MM),
        }
    }

    /// The pixels of `runs` of `layer`, whose middle is `height_mm` above the plate, that no
    /// contact holds, each with its piece, in reading order.
    fn leave(&self, mut runs: Vec<(Run, u32)>, layer: &Cured, height_mm: f64) -> Vec<(Run, u32)> {
        let [pixel_x, _] = layer.pixel_mm();
        let near: Vec<_> = self
            .at_mm
            .iter()
            .filter(|at| (at[2] - height_mm).abs() <= self.near_mm)
            .collect();
        if near.is_empty() {
            return runs;
        }
        let mut left = Vec::new();
        for ((row, x0, x1), piece) in runs.drain(..) {
            let [_, y_mm] = layer.pixel_centre([x0, row]);
            // The columns whose centres each contact holds on this row.
            let mut held: Vec<(u32, u32)> = near
                .iter()
                .filter_map(|&&[x, y, _]| {
                    let half = (self.reach_mm.powi(2) - (y - y_mm).powi(2)).sqrt();
                    // Not a number past the reach.
                    (half >= 0.0).then(|| {
                        let column = |mm: f64| (mm / pixel_x - 0.5).max(0.0);
                        (
                            column(x - half).ceil() as u32,
                            column(x + half).floor() as u32 + 1,
                        )
                    })
                })
                .collect();
            held.sort_unstable();
            let mut from = x0;
            for (a, b) in held {
                if a.min(x1) > from {
                    left.push(((row, from, a.min(x1)), piece));
                }
                from = from.max(b);
            }
            if from < x1 {
                left.push(((row, from, x1), piece));
            }
        }
        left
    }
}

/// What a layer cures beyond the reach of the layer under it and of the supports. It depends on
/// those two layers only, so it can be worked out for many layers at once.
#[derive(Debug, Clone, Default)]
pub struct Beyond {
    parts: Vec<Part>,
}

impl Beyond {
    /// What `layer` cures farther than the reach from everything cured in `below`, the layer
    /// under it, and that no contact of `supports` holds; nothing for the first layer, which lies
    /// on the plate. `height_mm` is how far the middle of `layer` is above the plate.
    pub fn of(layer: &Cured, below: Option<&Cured>, supports: &Contacts, height_mm: f64) -> Beyond {
        let Some(below) = below else {
            return Beyond::default();
        };
        // A piece with nothing under it is an island, never an overhang.
        let resting: Vec<bool> = shared_pixels(layer, below, |_| true)
            .iter()
            .map(|&shared| shared > 0)
            .collect();
        let bare = bare(layer, below, &resting);
        if bare.is_empty() {
            return Beyond::default();
        }
        let under = Squares::of(below);
        let far = supports.leave(under.beyond_reach(&bare), layer, height_mm);
        let mut roots = Roots::new(far.len());
        join(&far, |&(run, _)| run, &mut roots);
        let mut part_of = vec![usize::MAX; far.len()];
        let mut parts: Vec<Part> = Vec::new();
        let [pixel_x, pixel_y] = layer.pixel_mm();
        for (index, &(run, piece)) in far.iter().enumerate() {
            let root = roots.root(index);
            if part_of[root] == usize::MAX {
                part_of[root] = parts.len();
                parts.push(Part {
                    piece,
                    runs: Vec::new(),
                    area_mm2: 0.0,
                    reach_mm: 0.0,
                    at_mm: [0.0; 2],
                });
            }
            let part = &mut parts[part_of[root]];
            part.runs.push(run);
            part.area_mm2 += f64::from(run.2 - run.1) * pixel_x * pixel_y;
        }
        parts.retain(|part| part.area_mm2 >= MIN_OVERHANG_MM2);
        for part in &mut parts {
            let (reach_mm, spot) = under.farthest(&part.runs);
            (part.reach_mm, part.at_mm) = (reach_mm, layer.pixel_centre(spot));
        }
        Beyond { parts }
    }
}

/// A connected part of one layer beyond the reach.
#[derive(Debug, Clone)]
struct Part {
    /// The piece of the layer it is of.
    piece: u32,
    /// Its pixels, in reading order.
    runs: Vec<Run>,
    area_mm2: f64,
    /// How far its farthest spot is from what holds it, millimetres.
    reach_mm: f64,
    /// That spot, millimetres from the screen's lower left corner.
    at_mm: [f64; 2],
}

impl Part {
    fn cells(&self, cells: Cells, layer: u32) -> Extent {
        let mut extent = Extent::new(cells);
        extent.add(layer, self.runs.iter().copied());
        extent
    }
}

/// Whether some cell of `b` is within `limit_mm` of some cell of `a`, measured across the
/// room between them. Each holds cells of one layer, of `cell_mm` along x and y.
fn near(a: &Extent, b: &Extent, cell_mm: [f64; 2], limit_mm: f64) -> bool {
    let rows = (limit_mm / cell_mm[1]) as u32 + 1;
    b.runs.iter().any(|q| {
        let start = a.runs.partition_point(|p| p.row + rows < q.row);
        a.runs[start..]
            .iter()
            .take_while(|p| p.row <= q.row + rows)
            .any(|p| {
                let down = p.row.abs_diff(q.row).saturating_sub(1);
                let across = p.x0.saturating_sub(q.x1).max(q.x0.saturating_sub(p.x1));
                (f64::from(across) * cell_mm[0]).hypot(f64::from(down) * cell_mm[1]) <= limit_mm
            })
    })
}

/// The pixels of the `resting` pieces of `layer` farther than the reach from everything cured in
/// the same row of `below`, each with its piece, in reading order. The others are within the reach
/// whatever the other rows hold, which leaves few pixels to measure on a slope.
fn bare(layer: &Cured, below: &Cured, resting: &[bool]) -> Vec<(Run, u32)> {
    let lower = below.spans();
    let along = (REACH_MM / layer.pixel_mm()[0] + 1e-9) as u32;
    let mut first = 0;
    let mut bare = Vec::new();
    for span in layer.spans() {
        while first < lower.len()
            && (lower[first].row, lower[first].x1 + along) <= (span.row, span.x0)
        {
            first += 1;
        }
        if !resting[span.piece as usize] {
            continue;
        }
        let mut x = span.x0;
        for under in lower[first..]
            .iter()
            .take_while(|under| (under.row, under.x0) < (span.row, span.x1 + along))
        {
            let low = under.x0.saturating_sub(along).min(span.x1);
            if low > x {
                bare.push(((span.row, x, low), span.piece));
            }
            x = x.max(under.x1 + along);
        }
        if x < span.x1 {
            bare.push(((span.row, x, span.x1), span.piece));
        }
    }
    bare
}

/// The squares of whole pixels in which a layer cures anything. A row of squares is read from
/// the layer when it is first asked for, since only the rows near a bare pixel are.
struct Squares<'a> {
    layer: &'a Cured,
    /// Pixels of one square along x and y.
    px: [u32; 2],
    /// Width and depth of one square, millimetres.
    mm: [f64; 2],
    /// For each row of squares from the top, the squares `x0..x1` that cure, sorted; they do not
    /// touch.
    rows: Vec<OnceCell<Vec<(u32, u32)>>>,
}

impl<'a> Squares<'a> {
    fn of(layer: &'a Cured) -> Squares<'a> {
        let pixel_mm = layer.pixel_mm();
        let px = pixel_mm.map(|pixel| fewest(SQUARE_MM, pixel));
        let mm = [0, 1].map(|axis| f64::from(px[axis]) * pixel_mm[axis]);
        let rows = layer.spans().last().map_or(0, |span| span.row / px[1] + 1);
        Squares {
            layer,
            px,
            mm,
            rows: (0..rows).map(|_| OnceCell::new()).collect(),
        }
    }

    fn row(&self, row: u32) -> &[(u32, u32)] {
        let Some(squares) = self.rows.get(row as usize) else {
            return &[];
        };
        squares.get_or_init(|| {
            let [across, down] = self.px;
            let spans = self.layer.spans();
            let start = spans.partition_point(|span| span.row < row * down);
            let mut runs: Vec<(u32, u32)> = spans[start..]
                .iter()
                .take_while(|span| span.row < (row + 1) * down)
                .map(|span| (span.x0 / across, (span.x1 - 1) / across + 1))
                .collect();
            runs.sort_unstable();
            runs.dedup_by(|next, last| {
                let touches = next.0 <= last.1;
                if touches {
                    last.1 = last.1.max(next.1);
                }
                touches
            });
            runs
        })
    }

    /// The pixels of `bare` whose square is farther than the reach from every square here.
    fn beyond_reach(&self, bare: &[(Run, u32)]) -> Vec<(Run, u32)> {
        let [across, down] = self.px;
        let [width_mm, depth_mm] = self.mm;
        // For each distance in rows, the squares along a row that stay within the reach.
        let within: Vec<u32> = (0u32..)
            .map(|rows| f64::from(rows) * depth_mm)
            .take_while(|&away_mm| away_mm <= REACH_MM + 1e-9)
            .map(|away_mm| {
                let along_mm = (REACH_MM * REACH_MM - away_mm * away_mm).max(0.0).sqrt();
                (along_mm / width_mm + 1e-9) as u32
            })
            .collect();
        let mut far = Vec::new();
        let (mut left, mut next) = (Vec::new(), Vec::new());
        for &((row, x0, x1), piece) in bare {
            left.clear();
            left.push((x0, x1));
            let square_row = row / down;
            'rows: for (rows, &half) in (0u32..).zip(&within) {
                let above = square_row.checked_sub(rows).filter(|_| rows > 0);
                for near in [above, Some(square_row + rows)].into_iter().flatten() {
                    let runs = self.row(near);
                    let start = runs.partition_point(|run| (run.1 + half) * across <= x0);
                    for run in &runs[start..] {
                        let low = run.0.saturating_sub(half) * across;
                        if low >= x1 {
                            break;
                        }
                        let high = (run.1 + half) * across;
                        next.clear();
                        for &(a, b) in &left {
                            if a < low {
                                next.push((a, b.min(low)));
                            }
                            if b > high {
                                next.push((a.max(high), b));
                            }
                        }
                        std::mem::swap(&mut left, &mut next);
                        if left.is_empty() {
                            break 'rows;
                        }
                    }
                }
            }
            far.extend(left.iter().map(|&(a, b)| ((row, a, b), piece)));
        }
        far
    }

    /// The distance from square `x` of `row` to the nearest square here, millimetres between
    /// their centres. Some square must be here.
    fn distance_mm(&self, row: u32, x: u32) -> f64 {
        let [width_mm, depth_mm] = self.mm;
        let mut best = f64::INFINITY;
        for rows in 0u32.. {
            let away_mm = f64::from(rows) * depth_mm;
            if away_mm >= best {
                break;
            }
            let above = row.checked_sub(rows).filter(|_| rows > 0);
            for near in [above, Some(row + rows)].into_iter().flatten() {
                let runs = self.row(near);
                let past = runs.partition_point(|run| run.1 <= x);
                let after = runs.get(past).map(|run| run.0.saturating_sub(x));
                let before = past.checked_sub(1).map(|left| x - (runs[left].1 - 1));
                if let Some(along) = after.into_iter().chain(before).min() {
                    best = best.min((f64::from(along) * width_mm).hypot(away_mm));
                }
            }
        }
        best
    }

    /// How far the pixels of `runs` get from every square here, and of the spots that far the
    /// one nearest their middle, column and row: on a straight edge, the middle of the edge.
    fn farthest(&self, runs: &[Run]) -> (f64, [u32; 2]) {
        /// Distances this near are the same but for rounding, millimetres.
        const SAME_MM: f64 = 1e-9;
        let [across, down] = self.px;
        let mut best_mm = 0.0;
        let mut spots: Vec<[u32; 2]> = Vec::new();
        let mut ranges = Vec::new();
        for &(row, x0, x1) in runs {
            ranges.push((x0 / across, (x1 - 1) / across + 1));
            while let Some((low, high)) = ranges.pop() {
                let middle = low + (high - low) / 2;
                let away_mm = self.distance_mm(row / down, middle);
                if away_mm > best_mm + SAME_MM {
                    best_mm = away_mm;
                    spots.clear();
                }
                if away_mm >= best_mm - SAME_MM {
                    let column = (middle * across + across / 2).clamp(x0, x1 - 1);
                    spots.push([column, row]);
                }
                let half = (middle - low).max(high - 1 - middle);
                if half > 0 && away_mm + f64::from(half) * self.mm[0] >= best_mm - SAME_MM {
                    if middle + 1 < high {
                        ranges.push((middle + 1, high));
                    }
                    if low < middle {
                        ranges.push((low, middle));
                    }
                }
            }
        }
        let count = spots.len().max(1) as f64;
        let middle =
            [0, 1].map(|axis| spots.iter().map(|spot| f64::from(spot[axis])).sum::<f64>() / count);
        let off = |spot: &[u32; 2]| {
            (f64::from(spot[0]) - middle[0]).hypot(f64::from(spot[1]) - middle[1])
        };
        let spot = spots.into_iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        (best_mm, spot.unwrap_or_default())
    }
}
