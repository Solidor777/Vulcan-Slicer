// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The lit pixels of one layer grouped into pieces.
//!
//! Algorithm: labelling of connected components over runs, joined with union-find. Source:
//! L. He, Y. Chao and K. Suzuki, "A Run-Based Two-Scan Labeling Algorithm", IEEE Transactions
//! on Image Processing 17(5), 2008. Chosen because a layer is already held as runs, so its cost
//! follows the outlines and not the screen. Pieces are joined over pixel sides, not corners.

use std::ops::Range;

use super::cups::Holes;
use super::pull::pull_n;
use crate::raster::LayerRuns;

/// One connected piece of a layer.
#[derive(Debug, Clone, Copy)]
pub(super) struct Piece {
    /// Cured area, square millimetres; a grey pixel counts for the share of light it gets.
    pub area_mm2: f64,
    /// The lit pixels, whatever their greys.
    pub lit_pixels: u64,
    /// Centre of the cured area, millimetres from the screen's top left corner.
    pub centre_mm: [f64; 2],
    /// The piece's peel force, newtons. The numbers rest on published pulls and one print of
    /// one resin, and are known to about a factor of three.
    pub pull_n: f64,
}

/// One layer's pieces, joined over their sides.
#[derive(Debug, Clone)]
pub struct Cured {
    pixels: [u32; 2],
    pixel_mm: [f64; 2],
    spans: Vec<Span>,
    pieces: Vec<Piece>,
    holes: Holes,
}

/// Lit pixels of one row, `x0..x1`, whatever their greys, and the piece they belong to.
#[derive(Debug, Clone, Copy)]
pub(super) struct Span {
    pub row: u32,
    pub x0: u32,
    pub x1: u32,
    pub piece: u32,
}

/// Groups a layer of `pixels` along x and y, the size of `runs`, into pieces in one pass over
/// its runs. A pixel is `pixel_mm` millimetres along x and y.
pub fn cure(runs: &LayerRuns, pixels: [u32; 2], pixel_mm: [f64; 2]) -> Cured {
    let [width, height] = pixels;
    let raw = spans(runs, width, pixel_mm);
    let mut roots = Roots::new(raw.len());
    join(&raw, &mut roots);

    let mut piece_of = vec![u32::MAX; raw.len()];
    let mut moments: Vec<Moments> = Vec::new();
    let mut spans = Vec::with_capacity(raw.len());
    for (index, span) in raw.iter().enumerate() {
        let root = roots.root(index);
        if piece_of[root] == u32::MAX {
            piece_of[root] = moments.len() as u32;
            moments.push(Moments::default());
        }
        let piece = piece_of[root];
        moments[piece as usize].merge(&span.moments);
        spans.push(Span {
            row: span.row,
            x0: span.x0,
            x1: span.x1,
            piece,
        });
    }

    Cured {
        pixels,
        pixel_mm,
        holes: Holes::of(&spans, height),
        spans,
        pieces: moments.iter().map(Moments::piece).collect(),
    }
}

impl Cured {
    /// The peel force of the whole layer, newtons: the sum of its pieces' pulls, since resin
    /// reaches each piece from its own edge. The numbers rest on published pulls and one print
    /// of one resin, and are known to about a factor of three.
    pub fn pull_n(&self) -> f64 {
        self.pieces.iter().map(|piece| piece.pull_n).sum()
    }

    pub(super) fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    pub(super) fn spans(&self) -> &[Span] {
        &self.spans
    }

    pub(super) fn holes(&self) -> &Holes {
        &self.holes
    }

    pub(super) fn pixel_mm(&self) -> [f64; 2] {
        self.pixel_mm
    }

    /// `at_mm`, millimetres from the screen's top left corner, as millimetres from its lower
    /// left corner.
    pub(super) fn lower_left(&self, at_mm: [f64; 2]) -> [f64; 2] {
        [
            at_mm[0],
            f64::from(self.pixels[1]) * self.pixel_mm[1] - at_mm[1],
        ]
    }

    /// The centre of the pixel of `piece` nearest the piece's middle, millimetres from the
    /// screen's top left corner. The middle itself may lie in a hole or beside the piece.
    pub(super) fn pixel_near_middle(&self, piece: u32) -> [f64; 2] {
        let [middle_x, middle_y] = self.pieces[piece as usize].centre_mm;
        let [pixel_x, pixel_y] = self.pixel_mm;
        let mut nearest = (f64::INFINITY, [middle_x, middle_y]);
        for span in self.spans.iter().filter(|span| span.piece == piece) {
            let column = (middle_x / pixel_x)
                .floor()
                .clamp(f64::from(span.x0), f64::from(span.x1 - 1));
            let at = [
                (column + 0.5) * pixel_x,
                (f64::from(span.row) + 0.5) * pixel_y,
            ];
            let distance = (at[0] - middle_x).hypot(at[1] - middle_y);
            if distance < nearest.0 {
                nearest = (distance, at);
            }
        }
        nearest.1
    }
}

/// A span while the layer is being read, with what its pixels add up to.
#[derive(Debug, Clone, Copy)]
struct Raw {
    row: u32,
    x0: u32,
    x1: u32,
    moments: Moments,
}

/// The lit stretches of each row in reading order. An anti-aliased edge is a run a pixel,
/// so runs are merged here rather than joined as pieces later.
fn spans(runs: &LayerRuns, width: u32, pixel_mm: [f64; 2]) -> Vec<Raw> {
    let mut spans: Vec<Raw> = Vec::new();
    // Where the next run starts, kept as row and column so a short run needs no division.
    let (mut row, mut x) = (0u32, 0u32);
    for run in runs.runs() {
        if run.grey == 0 {
            (row, x) = advanced(row, x, run.length, width);
            continue;
        }
        let weight = f64::from(run.grey) / 255.0;
        let mut left = run.length;
        while left > 0 {
            let x1 = x + left.min(width - x);
            match spans.last_mut() {
                Some(last) if last.row == row && last.x1 == x => last.x1 = x1,
                _ => spans.push(Raw {
                    row,
                    x0: x,
                    x1,
                    moments: Moments::default(),
                }),
            }
            if let Some(last) = spans.last_mut() {
                last.moments.add(row, x..x1, weight, pixel_mm);
            }
            left -= x1 - x;
            (row, x) = advanced(row, x, x1 - x, width);
        }
    }
    spans
}

/// The pixel `length` past column `x` of `row`, on a screen `width` wide.
fn advanced(row: u32, x: u32, length: u32, width: u32) -> (u32, u32) {
    match x.checked_add(length) {
        Some(end) if end < width => (row, end),
        _ => {
            let end = u64::from(x) + u64::from(length);
            let width = u64::from(width);
            (row + (end / width) as u32, (end % width) as u32)
        }
    }
}

/// Unites spans overlapping the row above.
fn join(spans: &[Raw], roots: &mut Roots) {
    let mut above = 0..0;
    let mut start = 0;
    while start < spans.len() {
        let row = spans[start].row;
        let end = start + spans[start..].iter().take_while(|s| s.row == row).count();
        if !above.is_empty() && spans[above.start].row + 1 == row {
            overlapping(spans, above, start..end, roots);
        }
        above = start..end;
        start = end;
    }
}

/// Unites every span of `here` with the spans of the row above it overlaps, walking both
/// rows once.
fn overlapping(spans: &[Raw], above: Range<usize>, here: Range<usize>, roots: &mut Roots) {
    let (mut up, mut down) = (above.start, here.start);
    while up < above.end && down < here.end {
        let (a, b) = (&spans[up], &spans[down]);
        if a.x0 < b.x1 && b.x0 < a.x1 {
            roots.union(up, down);
        }
        if a.x1 <= b.x1 {
            up += 1;
        } else {
            down += 1;
        }
    }
}

/// Union-find over the indices of a list.
pub(super) struct Roots {
    parent: Vec<usize>,
}

impl Roots {
    pub(super) fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
        }
    }

    pub(super) fn root(&mut self, mut index: usize) -> usize {
        while self.parent[index] != index {
            self.parent[index] = self.parent[self.parent[index]];
            index = self.parent[index];
        }
        index
    }

    pub(super) fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.parent[a.max(b)] = a.min(b);
    }
}

/// Area and its first and second moments about the screen's top left corner, millimetres.
#[derive(Debug, Clone, Copy, Default)]
struct Moments {
    lit_pixels: u64,
    area: f64,
    x: f64,
    y: f64,
    xx: f64,
    yy: f64,
}

impl Moments {
    /// Adds pixels `columns` of `row` as the rectangle of screen they cover, weighted by
    /// their grey.
    fn add(&mut self, row: u32, columns: Range<u32>, weight: f64, pixel_mm: [f64; 2]) {
        let [px, py] = pixel_mm;
        let (x0, x1) = (f64::from(columns.start) * px, f64::from(columns.end) * px);
        let (y0, y1) = (f64::from(row) * py, f64::from(row + 1) * py);
        let (across, down) = ((x1 - x0) * weight, (y1 - y0) * weight);

        self.lit_pixels += u64::from(columns.end - columns.start);
        self.area += across * (y1 - y0);
        self.x += down * (x1 * x1 - x0 * x0) / 2.0;
        self.xx += down * (x1.powi(3) - x0.powi(3)) / 3.0;
        self.y += across * (y1 * y1 - y0 * y0) / 2.0;
        self.yy += across * (y1.powi(3) - y0.powi(3)) / 3.0;
    }

    fn merge(&mut self, other: &Self) {
        self.lit_pixels += other.lit_pixels;
        self.area += other.area;
        self.x += other.x;
        self.y += other.y;
        self.xx += other.xx;
        self.yy += other.yy;
    }

    fn piece(&self) -> Piece {
        // The second moment about the area's own centre, mm^4.
        let polar =
            (self.xx - self.x * self.x / self.area) + (self.yy - self.y * self.y / self.area);
        Piece {
            area_mm2: self.area,
            lit_pixels: self.lit_pixels,
            centre_mm: [self.x / self.area, self.y / self.area],
            pull_n: pull_n(self.area, polar),
        }
    }
}
