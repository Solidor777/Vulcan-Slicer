// SPDX-License-Identifier: AGPL-3.0-only
//! Comparing two print files layer by layer at the screen's pixels, with the model as the judge
//! where they differ.

mod edges;
#[cfg(test)]
mod tests;
mod truth;

use std::cmp::Reverse;

use glam::{DVec2, I64Vec2, UVec2};
use vulcan_geom::Mesh;
use vulcan_task::{Cancelled, TaskContext};

use crate::print::{PrintError, PrintFile};
use crate::raster::{LayerRuns, Screen};
use edges::{Gray, HALF, REACH_PX, Segments, Thin, fit_shift, outline};
use truth::{Model, Winding, corners};

/// The smallest one-sided region that is listed, pixels. Smaller ones are the rounding of edges;
/// they count in the totals.
const LISTED_PX: u64 = 10;

/// A one-sided region with a part over this many pixels, more than one pixel wide in both
/// directions, is a fault of one of the files.
const LARGE_PX: u64 = 100;

/// An edge point this near a corner of the model belongs to the corner, pixels.
const CORNER_PX: f64 = 3.0;

/// The most layers the shift is found on.
const FITTED_LAYERS: u32 = 9;

/// The most edge points of a layer that take part in a fit.
const FITTED_POINTS: usize = 20_000;

/// The layers read from the files before they are compared.
const AT_ONCE: u32 = 32;

/// The distance histogram: bins of 0.01 pixels up to [`REACH_PX`].
const BINS: usize = 5001;

/// One of the two files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The first file, the one under test.
    Ours,
    /// The second file, the reference.
    Theirs,
}

/// Neighbouring pixels that one file alone lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// The file that lights them.
    pub lit_by: Side,
    /// How many pixels.
    pub pixels: u64,
    /// The pixels of the largest part of them that is more than one pixel wide in both
    /// directions.
    pub wide_px: u64,
    /// The column and row of the first corner of the box round them, in the second file's
    /// pixels.
    pub at_px: [i64; 2],
    /// The width and height of that box, pixels.
    pub size_px: [i64; 2],
    /// The file the model agrees with over most of these pixels.
    pub right: Side,
}

/// How far the edge points of one kind are from the other file's edge. The limit of a kind is 1
/// pixel for straight edges and 2 pixels for thin parts and corners.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EdgeFacts {
    /// Points of both files.
    pub points: u64,
    /// The largest distance, pixels, at most 50.
    pub max_px: f64,
    /// Points over 1 pixel.
    pub over_1px: u64,
    /// Points over 2 pixels.
    pub over_2px: u64,
    /// Of the points over the limit, those where the model agrees with the first file.
    pub ours_right: u64,
    /// Of the points over the limit, those where the model agrees with the second file.
    pub theirs_right: u64,
}

impl EdgeFacts {
    fn add(&mut self, other: &EdgeFacts) {
        self.points += other.points;
        self.max_px = self.max_px.max(other.max_px);
        self.over_1px += other.over_1px;
        self.over_2px += other.over_2px;
        self.ours_right += other.ours_right;
        self.theirs_right += other.theirs_right;
    }
}

/// The edge points of each kind.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Kinds<T> {
    /// On edges that are neither thin nor at a corner.
    pub straight: T,
    /// Within 2 pixels of a lit part or a dark gap under 5 pixels wide, in either file.
    pub thin: T,
    /// Not thin, and within 3 pixels of a corner of the model's cut.
    pub corner: T,
}

/// One layer compared.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerReport {
    /// The layer, counted from 0.
    pub layer: u32,
    /// Pixels the first file alone lights.
    pub only_ours_px: u64,
    /// Pixels the second file alone lights.
    pub only_theirs_px: u64,
    /// The one-sided regions of 10 pixels or more, the largest first.
    pub regions: Vec<Region>,
    /// The distances between the edges.
    pub edges: Kinds<EdgeFacts>,
}

/// The distances of all edge points of one kind.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EdgeTotals {
    /// The counts over all layers.
    pub facts: EdgeFacts,
    /// The distance half of the points stay within, pixels.
    pub median_px: f64,
    /// The distance 999 points of 1,000 stay within, pixels.
    pub p999_px: f64,
}

/// What all layers add up to.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Totals {
    /// Pixels the first file alone lights.
    pub only_ours_px: u64,
    /// Pixels the second file alone lights.
    pub only_theirs_px: u64,
    /// One-sided regions with a wide part over 100 pixels where the model agrees with the second
    /// file.
    pub large_regions_ours_wrong: u64,
    /// One-sided regions with a wide part over 100 pixels where the model agrees with the first
    /// file.
    pub large_regions_theirs_wrong: u64,
    /// The distances between the edges.
    pub edges: Kinds<EdgeTotals>,
}

/// How two print files of one model differ.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// How far the second file's picture is from the first's, pixels across and down. It is
    /// taken out before the layers are compared.
    pub shift_px: [f64; 2],
    /// The median distance between the model's cut and the second file's edge after the model
    /// is shifted onto it, pixels. A large value means the model does not judge these files.
    pub model_fit_px: f64,
    /// The sums over all layers.
    pub totals: Totals,
    /// Every layer, the worst first: by its largest region, then by its one-sided pixels, then
    /// by its edge points over the limit.
    pub layers: Vec<LayerReport>,
}

/// Why two files could not be compared. The text is one plain sentence for a person.
#[derive(Debug, thiserror::Error)]
pub enum CompareError {
    /// A file could not be read.
    #[error(transparent)]
    Print(#[from] PrintError),
    /// The files are drawn for screens of different pixel counts.
    #[error("The two files are not drawn for the same screen.")]
    Screens,
    /// The caller asked to stop.
    #[error("Stopped.")]
    Stopped,
}

impl From<Cancelled> for CompareError {
    fn from(_: Cancelled) -> CompareError {
        CompareError::Stopped
    }
}

/// Compares every layer of `ours` with the same layer of `theirs`. A layer only one file has is
/// compared with a dark one.
///
/// Both files must show `model` as its own coordinates have it, moved but not turned or scaled,
/// with its lowest point on the plate.
pub fn compare(
    ours: &mut PrintFile,
    theirs: &mut PrintFile,
    model: &Mesh,
    task: &TaskContext,
) -> Result<Report, CompareError> {
    let screen = theirs.settings().screen;
    if ours.settings().screen.pixels != screen.pixels {
        return Err(CompareError::Screens);
    }
    let count = ours.layers().max(theirs.layers());
    let model = Model::new(model, theirs.settings().layer_mm, count as usize, task)?;

    // The middle half of the layers, evenly spread.
    let (first, span) = (count / 4, count - count / 4 * 2);
    let fitted = FITTED_LAYERS.min(span);
    let mut between = Vec::new();
    let mut to_model = Vec::new();
    for pick in 0..fitted {
        task.check()?;
        let layer = first + pick * span / fitted;
        let [a, b] = [edges_alone(ours, layer)?, edges_alone(theirs, layer)?];
        let cut = model.cut(layer as usize, &screen, DVec2::ZERO);
        to_model.push((b.points.clone(), Segments::new(cut)));
        between.push((a.points, Segments::new(b.lines)));
    }
    let (shift, _) = fit_shift(&between);
    let (onto_model, model_fit_px) = fit_shift(&to_model);
    let judge = Judge {
        model,
        screen,
        shift,
        model_shift: -onto_model,
    };

    let mut layers = Vec::new();
    let mut bins: Kinds<Vec<u64>> = Kinds {
        straight: vec![0; BINS],
        thin: vec![0; BINS],
        corner: vec![0; BINS],
    };
    let mut next = 0;
    while next < count {
        let mut batch = Vec::new();
        for layer in next..count.min(next + AT_ONCE) {
            batch.push((layer, read(ours, layer)?, read(theirs, layer)?));
        }
        next += batch.len() as u32;
        // One layer a chunk, so that a worker holds one pair of pictures at a time.
        let done = task.map_chunks(&batch, 1, |_, one| {
            let (layer, ours, theirs) = &one[0];
            judge.layer(*layer, ours, theirs)
        })?;
        for (report, distances) in done {
            for (sum, found) in [
                (&mut bins.straight, distances.straight),
                (&mut bins.thin, distances.thin),
                (&mut bins.corner, distances.corner),
            ] {
                for bin in found {
                    sum[bin] += 1;
                }
            }
            layers.push(report);
        }
        task.set_progress(next as f32 / count as f32);
    }

    let totals = totals(&layers, &bins);
    layers.sort_by_key(|layer| {
        let largest = layer.regions.first().map_or(0, |region| region.pixels);
        let e = &layer.edges;
        let over = e.straight.over_1px + e.thin.over_2px + e.corner.over_2px;
        Reverse((largest, layer.only_ours_px + layer.only_theirs_px, over))
    });
    Ok(Report {
        shift_px: shift.to_array(),
        model_fit_px,
        totals,
        layers,
    })
}

/// The pixels of a layer; dark where the file has none.
fn read(file: &mut PrintFile, layer: u32) -> Result<LayerRuns, PrintError> {
    if layer < file.layers() {
        return file.layer(layer);
    }
    let [width, height] = file.settings().screen.pixels;
    Ok(LayerRuns::from_runs(width, height, []))
}

/// The edges of one file's layer, thinned to what a fit needs.
struct FitEdges {
    points: Vec<DVec2>,
    lines: Vec<[DVec2; 2]>,
}

fn edges_alone(file: &mut PrintFile, layer: u32) -> Result<FitEdges, PrintError> {
    let runs = read(file, layer)?;
    let window = window(lit_box(&runs).into_iter());
    let outline = outline(&Gray::new(&runs, window));
    let every = outline.points.len().div_ceil(FITTED_POINTS).max(1);
    Ok(FitEdges {
        points: outline.points.iter().step_by(every).map(|p| p[0]).collect(),
        lines: outline.lines,
    })
}

/// The box round the lit pixels of a layer, as [`LayerRuns::lit_bounds`] has it.
fn lit_box(runs: &LayerRuns) -> Option<[I64Vec2; 2]> {
    runs.lit_bounds()
        .map(|corners| corners.map(|corner| UVec2::from(corner).as_i64vec2()))
}

/// The box round all of `bounds` with a dark margin, wide enough for the shapes that find thin
/// parts.
fn window(bounds: impl Iterator<Item = [I64Vec2; 2]>) -> [I64Vec2; 2] {
    bounds
        .reduce(|[a, b], [c, d]| [a.min(c), b.max(d)])
        .map_or([I64Vec2::ZERO; 2], |[low, high]| [low - 8, high + 8])
}

/// What every layer is compared with.
struct Judge<'a> {
    model: Model<'a>,
    screen: Screen,
    /// Takes a place in the first file to the second.
    shift: DVec2,
    /// Takes the model's cut to where the second file shows it.
    model_shift: DVec2,
}

impl Judge<'_> {
    /// One layer's report, and the histogram bin of every edge point of each kind.
    fn layer(
        &self,
        layer: u32,
        ours: &LayerRuns,
        theirs: &LayerRuns,
    ) -> (LayerReport, Kinds<Vec<usize>>) {
        let moved = |[low, high]: [I64Vec2; 2]| {
            [
                low + self.shift.floor().as_i64vec2(),
                high + self.shift.ceil().as_i64vec2(),
            ]
        };
        let (a, b) = (lit_box(ours), lit_box(theirs));
        let window = window(a.into_iter().chain(a.map(moved)).chain(b));
        let (ours, theirs) = (Gray::new(ours, window), Gray::new(theirs, window));
        let cut = self
            .model
            .cut(layer as usize, &self.screen, self.model_shift);
        let at_corners = Segments::new(corners(&cut).into_iter().map(|c| [c, c]).collect());
        let winding = Winding::new(cut);

        let mut report = LayerReport {
            layer,
            only_ours_px: 0,
            only_theirs_px: 0,
            regions: Vec::new(),
            edges: Kinds::default(),
        };
        let mut bins = Kinds::<Vec<usize>>::default();
        self.edges(
            &ours,
            &theirs,
            &at_corners,
            &winding,
            &mut report.edges,
            &mut bins,
        );
        self.regions(&ours, &theirs, &winding, &mut report);
        (report, bins)
    }

    fn edges(
        &self,
        ours: &Gray,
        theirs: &Gray,
        at_corners: &Segments,
        winding: &Winding,
        facts: &mut Kinds<EdgeFacts>,
        bins: &mut Kinds<Vec<usize>>,
    ) {
        let mut a = outline(ours);
        for place in a.points.iter_mut().chain(&mut a.lines).flatten() {
            *place += self.shift;
        }
        let b = outline(theirs);
        let (thin_a, thin_b) = (Thin::new(ours), Thin::new(theirs));
        let lines_a = Segments::new(a.lines);
        let lines_b = Segments::new(b.lines);
        for (points, other) in [(&a.points, &lines_b), (&b.points, &lines_a)] {
            for &[point, bright] in points {
                let near = other.nearest(point, REACH_PX);
                let distance = near.as_ref().map_or(REACH_PX, |near| near.distance);
                let thin = thin_b.holds(point) || thin_a.holds(point - self.shift);
                let (kind, bin, limit) = if thin {
                    (&mut facts.thin, &mut bins.thin, 2.0)
                } else if at_corners.nearest(point, CORNER_PX).is_some() {
                    (&mut facts.corner, &mut bins.corner, 2.0)
                } else {
                    (&mut facts.straight, &mut bins.straight, 1.0)
                };
                kind.points += 1;
                kind.max_px = kind.max_px.max(distance);
                kind.over_1px += u64::from(distance > 1.0);
                kind.over_2px += u64::from(distance > 2.0);
                bin.push(((distance * 100.0) as usize).min(BINS - 1));
                if distance <= limit {
                    continue;
                }
                // Half way to the other edge, or in the lit pixel where there is none, one file
                // lights and the other does not.
                let probe = near.map_or(bright, |near| point.midpoint(near.foot));
                let lit_ours = ours.sample(probe - self.shift) > HALF;
                let lit_theirs = theirs.sample(probe) > HALF;
                if lit_ours != lit_theirs {
                    if winding.solid(probe) == lit_ours {
                        kind.ours_right += 1;
                    } else {
                        kind.theirs_right += 1;
                    }
                }
            }
        }
    }

    /// Fills in the one-sided pixels and regions of a layer.
    fn regions(&self, ours: &Gray, theirs: &Gray, winding: &Winding, report: &mut LayerReport) {
        let origin = theirs.origin;
        for side in [Side::Ours, Side::Theirs] {
            let mut spans = Vec::new();
            for row in 0..theirs.height as i64 {
                let y = origin.y + row;
                let mut start = None;
                for column in 0..=theirs.width as i64 {
                    let x = origin.x + column;
                    let centre = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                    let a = ours.sample(centre - self.shift) > HALF;
                    let b = theirs.sample(centre) > HALF;
                    let one_sided = a != b && a == (side == Side::Ours);
                    match (one_sided, start) {
                        (true, None) => start = Some(x),
                        (false, Some(from)) => {
                            spans.push(Span { y, from, to: x });
                            start = None;
                        }
                        _ => {}
                    }
                }
            }
            let pixels: u64 = spans.iter().map(|span| (span.to - span.from) as u64).sum();
            match side {
                Side::Ours => report.only_ours_px = pixels,
                Side::Theirs => report.only_theirs_px = pixels,
            }
            for group in joined(&spans) {
                let pixels: u64 = group.iter().map(|s| (s.to - s.from) as u64).sum();
                if pixels < LISTED_PX {
                    continue;
                }
                let wide_px = widest_part(&group);
                let mut low = I64Vec2::MAX;
                let mut high = I64Vec2::MIN;
                let mut solid = 0;
                for span in group {
                    low = low.min(I64Vec2::new(span.from, span.y));
                    high = high.max(I64Vec2::new(span.to, span.y + 1));
                    solid += (span.from..span.to)
                        .filter(|&x| winding.solid(DVec2::new(x as f64 + 0.5, span.y as f64 + 0.5)))
                        .count() as u64;
                }
                let other = match side {
                    Side::Ours => Side::Theirs,
                    Side::Theirs => Side::Ours,
                };
                report.regions.push(Region {
                    lit_by: side,
                    pixels,
                    wide_px,
                    at_px: low.to_array(),
                    size_px: (high - low).to_array(),
                    right: if solid * 2 > pixels { side } else { other },
                });
            }
        }
        report.regions.sort_by_key(|region| Reverse(region.pixels));
    }
}

/// The pixels of one row from column `from` to one before `to`.
#[derive(Clone, Copy)]
struct Span {
    y: i64,
    from: i64,
    to: i64,
}

/// The spans, given row by row from left to right, in groups that touch at a side or a corner.
///
/// Source: the labelling of Rosenfeld and Pfaltz, "Sequential operations in digital picture
/// processing", 1966, over runs, with the union-find of Tarjan, 1975, for labels that turn out to
/// be one. Chosen because its cost follows the number of runs and not of pixels.
fn joined(spans: &[Span]) -> Vec<Vec<Span>> {
    fn root(parents: &mut [usize], mut at: usize) -> usize {
        while parents[at] != at {
            parents[at] = parents[parents[at]];
            at = parents[at];
        }
        at
    }
    let mut parents: Vec<usize> = (0..spans.len()).collect();
    // The first span that the row above may still hold.
    let mut above = 0;
    for (at, span) in spans.iter().enumerate() {
        while spans[above].y < span.y - 1
            || (spans[above].y == span.y - 1 && spans[above].to < span.from)
        {
            above += 1;
        }
        let mut other = above;
        while spans[other].y == span.y - 1 && spans[other].from <= span.to {
            let (a, b) = (root(&mut parents, at), root(&mut parents, other));
            parents[a] = b;
            other += 1;
        }
    }
    let mut groups = vec![Vec::new(); spans.len()];
    for (at, &span) in spans.iter().enumerate() {
        groups[root(&mut parents, at)].push(span);
    }
    groups.retain(|group| !group.is_empty());
    groups
}

/// The pixels of the largest joined part of `group` that squares of two by two of its pixels
/// cover. What is one pixel wide, as the rounding of an edge between pixels is, drops out. The
/// spans of `group` come row by row from left to right.
///
/// Source: the morphological opening of Serra, "Image Analysis and Mathematical Morphology",
/// 1982, with a square of two pixels, done on runs so that its cost does not follow the pixels.
fn widest_part(group: &[Span]) -> u64 {
    let mut squares = Vec::new();
    for upper in group {
        let below = group.partition_point(|span| span.y <= upper.y);
        for lower in group[below..].iter().take_while(|s| s.y == upper.y + 1) {
            let (from, to) = (upper.from.max(lower.from), upper.to.min(lower.to));
            if to - from >= 2 {
                squares.extend([upper.y, lower.y].map(|y| Span { y, from, to }));
            }
        }
    }
    squares.sort_unstable_by_key(|span| (span.y, span.from));
    squares.dedup_by(|next, kept| {
        let joins = next.y == kept.y && next.from <= kept.to;
        if joins {
            kept.to = kept.to.max(next.to);
        }
        joins
    });
    joined(&squares)
        .iter()
        .map(|part| part.iter().map(|s| (s.to - s.from) as u64).sum())
        .max()
        .unwrap_or(0)
}

fn totals(layers: &[LayerReport], bins: &Kinds<Vec<u64>>) -> Totals {
    let mut totals = Totals::default();
    for layer in layers {
        totals.only_ours_px += layer.only_ours_px;
        totals.only_theirs_px += layer.only_theirs_px;
        for region in layer.regions.iter().filter(|r| r.wide_px > LARGE_PX) {
            match region.right {
                Side::Ours => totals.large_regions_theirs_wrong += 1,
                Side::Theirs => totals.large_regions_ours_wrong += 1,
            }
        }
        totals.edges.straight.facts.add(&layer.edges.straight);
        totals.edges.thin.facts.add(&layer.edges.thin);
        totals.edges.corner.facts.add(&layer.edges.corner);
    }
    for (total, bins) in [
        (&mut totals.edges.straight, &bins.straight),
        (&mut totals.edges.thin, &bins.thin),
        (&mut totals.edges.corner, &bins.corner),
    ] {
        total.median_px = within(bins, 0.5);
        total.p999_px = within(bins, 0.999);
    }
    totals
}

/// The distance that the share `share` of the points in `bins` stay within, pixels.
fn within(bins: &[u64], share: f64) -> f64 {
    let wanted = share * bins.iter().sum::<u64>() as f64;
    if wanted == 0.0 {
        return 0.0;
    }
    let mut seen = 0;
    let at = bins.iter().position(|&count| {
        seen += count;
        seen as f64 >= wanted
    });
    (at.unwrap_or(BINS - 1) + 1) as f64 / 100.0
}
