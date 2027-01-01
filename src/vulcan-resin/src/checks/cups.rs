// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Holes sealed from below, which every lift pulls a vacuum in.
//!
//! Source: Encrust's suction cup reading. The dark pixels closed in on each layer are joined
//! into holes with union-find, and a hole air cannot reach from below is carried up the layers.
//! Chosen because it needs only the runs of one layer and of the layer under it.

use std::collections::HashSet;
use std::ops::Range;

use super::extent::{Cells, Extent};
use super::pieces::{Cured, Roots, Span};

/// What a full vacuum pulls on a square millimetre, newtons: one atmosphere.
pub(super) const VACUUM_N_PER_MM2: f64 = 0.101;
/// A sealed hole holding less resin than this is too shallow to name, mm^3: 0.02 ml, the
/// pocket under a letter's counter or a pin's socket.
const MIN_CUP_MM3: f64 = 20.0;

/// A hollow open to the film below and closed above, which pulls like a suction cup.
#[derive(Debug, Clone, PartialEq)]
pub struct Cup {
    /// The layer where it pulls hardest, counted from 0 at the lowest.
    pub layer: u32,
    /// The middle of the hollow on that layer, millimetres from the screen's lower left corner.
    pub at_mm: [f64; 2],
    /// A full vacuum over the hollow on that layer, newtons. The peel forces rest on published
    /// pulls and one print of one resin; read this one too as known to about a factor of three.
    pub force_n: f64,
    /// The resin the hollow holds, cubic millimetres.
    pub volume_mm3: f64,
    /// The layers the hollow is on.
    pub layers: Range<u32>,
    /// The middle of a dark pixel inside the hollow on its first layer, millimetres from the
    /// screen's lower left corner.
    pub low_mm: [f64; 2],
    /// The same on its last layer.
    pub high_mm: [f64; 2],
    /// The cells the hollow reaches into.
    pub extent: Extent,
}

/// A run of a row's dark pixels between two lit ones, and the hole it is part of.
#[derive(Debug, Clone, Copy)]
pub(super) struct Gap {
    pub row: u32,
    pub x0: u32,
    pub x1: u32,
    pub hole: u32,
}

/// Dark pixels closed in on every side by what a layer cures, as one region.
#[derive(Debug, Clone, Copy, Default)]
struct Hole {
    /// Whether air reaches it from below, through the layers already printed.
    vented: bool,
    cup: Option<u32>,
    pixels: u64,
    x_px: f64,
    y_px: f64,
}

/// The holes of one layer, read off that layer alone.
#[derive(Debug, Clone, Default)]
pub(super) struct Holes {
    gaps: Vec<Gap>,
    holes: Vec<Hole>,
}

/// Holes in each layer that air cannot reach from below: the plate under the first one,
/// or a ceiling the model printed over them.
#[derive(Debug, Clone)]
pub(super) struct Cups {
    cells: Cells,
    below_holes: Vec<(bool, Option<u32>)>,
    traced: Vec<Cup>,
}

impl Cups {
    pub(super) fn new(cells: Cells) -> Cups {
        Cups {
            cells,
            below_holes: Vec::new(),
            traced: Vec::new(),
        }
    }

    /// Reads the holes of layer `index`, `thickness_mm` thick, against the layer under it,
    /// or the plate where there is none.
    pub(super) fn push(
        &mut self,
        index: u32,
        layer: &Cured,
        below: Option<&Cured>,
        thickness_mm: f64,
    ) {
        let Holes { gaps, holes } = layer.holes();
        let mut holes = holes.clone();
        for gap in gaps {
            let hole = &mut holes[gap.hole as usize];
            let (vented, cup) = self.under(gap, below);
            hole.vented |= vented;
            hole.cup = hole.cup.or(cup);
        }
        let [pixel_x, pixel_y] = layer.pixel_mm();
        let pixel_mm2 = pixel_x * pixel_y;
        let inner = layer.holes().inner_pixels();
        for (number, hole) in holes
            .iter_mut()
            .enumerate()
            .filter(|(_, hole)| !hole.vented)
        {
            let dark_mm = layer.pixel_centre(inner[number]);
            let area_mm2 = hole.pixels as f64 * pixel_mm2;
            let force_n = area_mm2 * VACUUM_N_PER_MM2;
            let at_mm = layer.lower_left([
                hole.x_px / hole.pixels as f64 * pixel_x,
                hole.y_px / hole.pixels as f64 * pixel_y,
            ]);
            let id = *hole.cup.get_or_insert_with(|| {
                self.traced.push(Cup {
                    layer: index,
                    at_mm,
                    force_n: 0.0,
                    volume_mm3: 0.0,
                    layers: index..index + 1,
                    low_mm: dark_mm,
                    high_mm: dark_mm,
                    extent: Extent::new(self.cells),
                });
                (self.traced.len() - 1) as u32
            });
            let cup = &mut self.traced[id as usize];
            cup.volume_mm3 += area_mm2 * thickness_mm;
            cup.layers.end = index + 1;
            cup.high_mm = dark_mm;
            if force_n > cup.force_n {
                (cup.layer, cup.force_n, cup.at_mm) = (index, force_n, at_mm);
            }
        }
        // The runs of each cup's holes, put into its cells at once.
        let mut runs: Vec<(u32, (u32, u32, u32))> = gaps
            .iter()
            .filter_map(|gap| {
                let hole = &holes[gap.hole as usize];
                let cup = hole.cup.filter(|_| !hole.vented)?;
                Some((cup, (gap.row, gap.x0, gap.x1)))
            })
            .collect();
        runs.sort_by_key(|&(cup, _)| cup);
        for of_one in runs.chunk_by(|a, b| a.0 == b.0) {
            let cup = &mut self.traced[of_one[0].0 as usize];
            cup.extent.add(index, of_one.iter().map(|&(_, run)| run));
        }
        self.below_holes = holes.iter().map(|hole| (hole.vented, hole.cup)).collect();
    }

    /// The cup that each hole of the layer read last is part of.
    pub(super) fn of_holes(&self) -> impl Iterator<Item = Option<u32>> {
        self.below_holes.iter().map(|&(_, cup)| cup)
    }

    /// The cup that each hole of the layer read last is part of; none for a hole that air
    /// reaches from below.
    pub(super) fn open_below(&self) -> impl Iterator<Item = Option<u32>> {
        let holes = self.below_holes.iter();
        holes.map(|&(vented, cup)| cup.filter(|_| !vented))
    }

    /// The numbers of the cups that [`found`](Cups::found) gives.
    pub(super) fn kept(&self, closed: &HashSet<u32>) -> HashSet<u32> {
        (0..)
            .zip(&self.traced)
            .filter(|(number, cup)| !closed.contains(number) && cup.volume_mm3 >= MIN_CUP_MM3)
            .map(|(number, _)| number)
            .collect()
    }

    /// Every sealed hole deep enough to name, without the cups numbered in `closed`.
    pub(super) fn found(self, closed: &HashSet<u32>) -> Vec<Cup> {
        (0..)
            .zip(self.traced)
            .filter(|(number, cup)| !closed.contains(number) && cup.volume_mm3 >= MIN_CUP_MM3)
            .map(|(_, cup)| cup)
            .collect()
    }

    /// Whether air reaches `gap` from the layer under it, and the sealed cup it carries on
    /// where it does not.
    fn under(&self, gap: &Gap, below: Option<&Cured>) -> (bool, Option<u32>) {
        let Some(below) = below else {
            return (false, None);
        };
        let (mut vented, mut cup) = (false, None);
        let open = open_beside(gap, below, |hole| {
            let (hole_vented, hole_cup) = self.below_holes[hole as usize];
            vented |= hole_vented;
            cup = cup.or(hole_cup);
        });
        (vented || open, cup)
    }
}

/// Whether some pixel of `gap` is open air in `beside`, the layer under or over it: neither
/// cured there nor part of a hole. Calls `shared` with each hole there that `gap` shares a
/// pixel with.
pub(super) fn open_beside(gap: &Gap, beside: &Cured, mut shared: impl FnMut(u32)) -> bool {
    let overlap = |x0: u32, x1: u32| gap.x1.min(x1).saturating_sub(gap.x0.max(x0));
    let spans = beside.spans();
    let mut covered: u32 = spans[row_range(spans, gap.row, |span| span.row)]
        .iter()
        .map(|span| overlap(span.x0, span.x1))
        .sum();
    let gaps = &beside.holes().gaps;
    for other in &gaps[row_range(gaps, gap.row, |other| other.row)] {
        let pixels = overlap(other.x0, other.x1);
        if pixels > 0 {
            covered += pixels;
            shared(other.hole);
        }
    }
    covered < gap.x1 - gap.x0
}

/// The entries of `sorted`, ordered by row, that lie on `row`.
fn row_range<T>(sorted: &[T], row: u32, row_of: impl Fn(&T) -> u32) -> std::ops::Range<usize> {
    let start = sorted.partition_point(|entry| row_of(entry) < row);
    let end = sorted.partition_point(|entry| row_of(entry) <= row);
    start..end
}

impl Holes {
    /// The runs of every hole, in reading order.
    pub(super) fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// How many holes there are; a gap's `hole` is below this.
    pub(super) fn count(&self) -> usize {
        self.holes.len()
    }

    /// For each hole, the pixel of it nearest its middle: column and row from the screen's top
    /// left corner.
    pub(super) fn inner_pixels(&self) -> Vec<[u32; 2]> {
        let mut nearest = vec![(f64::INFINITY, [0; 2]); self.count()];
        for gap in &self.gaps {
            let (_, [middle_x, middle_y]) = self.middle(gap.hole);
            let column = middle_x
                .floor()
                .clamp(f64::from(gap.x0), f64::from(gap.x1 - 1));
            let [x, y] = [column + 0.5, f64::from(gap.row) + 0.5];
            let distance = (x - middle_x).powi(2) + (y - middle_y).powi(2);
            let best = &mut nearest[gap.hole as usize];
            if distance < best.0 {
                *best = (distance, [column as u32, gap.row]);
            }
        }
        nearest.into_iter().map(|(_, pixel)| pixel).collect()
    }

    /// The pixels of `hole` and its middle, in pixels from the screen's top left corner. The
    /// middle may lie beside the hole.
    pub(super) fn middle(&self, hole: u32) -> (u64, [f64; 2]) {
        let Hole {
            pixels, x_px, y_px, ..
        } = self.holes[hole as usize];
        (pixels, [x_px / pixels as f64, y_px / pixels as f64])
    }

    /// The dark runs between lit ones of a layer's `spans` on a screen `height` rows tall, in
    /// reading order and grouped into holes, leaving out open air reaching the screen's edge.
    pub(super) fn of(spans: &[Span], height: u32) -> Self {
        let gaps = gaps_between(spans);
        let rows = match (spans.first(), spans.last()) {
            (Some(first), Some(last)) => first.row..last.row + 1,
            _ => 0..0,
        };
        let lit = RowStarts::of(spans.iter().map(|span| span.row), rows.clone());
        let dark = RowStarts::of(gaps.iter().map(|gap| gap.row), rows);
        let outside = gaps.len();
        let mut roots = Roots::new(outside + 1);
        for (index, gap) in gaps.iter().enumerate() {
            for next in [gap.row.checked_sub(1), gap.row.checked_add(1)] {
                let Some(next) = next.filter(|next| *next < height) else {
                    roots.union(index, outside);
                    continue;
                };
                let lit = lit.row(next);
                if lit.is_empty() {
                    roots.union(index, outside);
                    continue;
                }
                // Past the row's first or last lit pixel is open air.
                if gap.x0 < spans[lit.start].x0 || gap.x1 > spans[lit.end - 1].x1 {
                    roots.union(index, outside);
                }
                for other in dark.row(next) {
                    if gaps[other].x0 < gap.x1 && gap.x0 < gaps[other].x1 {
                        roots.union(index, other);
                    }
                }
            }
        }
        numbered(&gaps, &mut roots, outside)
    }
}

/// The dark runs between two lit spans of one row.
fn gaps_between(spans: &[Span]) -> Vec<Gap> {
    spans
        .windows(2)
        .filter(|pair| pair[0].row == pair[1].row && pair[1].x0 > pair[0].x1)
        .map(|pair| Gap {
            row: pair[0].row,
            x0: pair[0].x1,
            x1: pair[1].x0,
            hole: 0,
        })
        .collect()
}

/// Where each row's entries start in a list ordered by row, over the rows `first..` it
/// holds: row `r` is `starts[r - first]..starts[r - first + 1]`.
struct RowStarts {
    first: u32,
    starts: Vec<usize>,
}

impl RowStarts {
    fn of(rows: impl Iterator<Item = u32>, held: std::ops::Range<u32>) -> Self {
        let mut starts = vec![0; held.len() + 1];
        for row in rows {
            starts[(row - held.start) as usize + 1] += 1;
        }
        for row in 1..starts.len() {
            starts[row] += starts[row - 1];
        }
        Self {
            first: held.start,
            starts,
        }
    }

    /// The entries on `row`, none for a row outside those held.
    fn row(&self, row: u32) -> std::ops::Range<usize> {
        let Some(at) = row.checked_sub(self.first).map(|at| at as usize) else {
            return 0..0;
        };
        match (self.starts.get(at), self.starts.get(at + 1)) {
            (Some(&start), Some(&end)) => start..end,
            _ => 0..0,
        }
    }
}

/// The gaps not joined to the outside, each with the number of the hole it is part of,
/// and what each hole holds.
fn numbered(gaps: &[Gap], roots: &mut Roots, outside: usize) -> Holes {
    let outside_root = roots.root(outside);
    let mut numbered = vec![u32::MAX; outside + 1];
    let mut holes: Vec<Hole> = Vec::new();
    let mut kept = Vec::new();
    for (index, gap) in gaps.iter().enumerate() {
        let root = roots.root(index);
        if root == outside_root {
            continue;
        }
        if numbered[root] == u32::MAX {
            numbered[root] = holes.len() as u32;
            holes.push(Hole::default());
        }
        let hole = &mut holes[numbered[root] as usize];
        let pixels = u64::from(gap.x1 - gap.x0);
        hole.pixels += pixels;
        hole.x_px += f64::from(gap.x0 + gap.x1) / 2.0 * pixels as f64;
        hole.y_px += (f64::from(gap.row) + 0.5) * pixels as f64;
        kept.push(Gap {
            hole: numbered[root],
            ..*gap
        });
    }
    Holes { gaps: kept, holes }
}
