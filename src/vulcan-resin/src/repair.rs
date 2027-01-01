// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! Mends drawn layers: joins loose pieces over small gaps, removes loose specks and marks the
//! empty layers to leave out.
//!
//! Source: UVtools' `OperationRepairLayers`, which attaches and removes islands and removes empty
//! layers. Here the work runs from the lowest layer up, each read against the repaired one below,
//! so a speck that rested on a removed speck is loose when its own layer is read and one pass is
//! enough. What counts as loose and as a grain is the rule of the checks. A grain, too small to
//! name, is neither joined nor counted. Where empty layers are left out, what is above them comes
//! down, so a piece over them is judged against the last lit layer, or the plate.

use std::collections::VecDeque;

use crate::checks::{Cured, Rest, gaps, rests};
use crate::raster::{LayerRuns, Run};

/// Which repairs are made. The default makes none.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RepairSettings {
    /// A loose piece of at most this cured area is removed, square millimetres; 0 removes none.
    pub speck_mm2: f64,
    /// A loose piece with at most this many empty layers between it and cured pixels under it is
    /// joined to them; 0 joins none.
    pub join_layers: u32,
    /// Whether a layer with nothing cured is marked as skipped.
    pub skip_empty: bool,
}

impl RepairSettings {
    /// Whether no repair is made.
    pub fn is_off(&self) -> bool {
        self.speck_mm2 == 0.0 && self.join_layers == 0 && !self.skip_empty
    }
}

/// Pixels `x0..x1` of one row, all of one grey. Rows run from the top of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRun {
    /// The row.
    pub row: u32,
    /// The first column.
    pub x0: u32,
    /// The column past the last.
    pub x1: u32,
    /// The grey, from 1 to 255.
    pub grey: u8,
}

/// What the repair changed on one layer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayerRepair {
    /// The pixels of the removed specks with the greys they had, in reading order.
    pub removed: Vec<PixelRun>,
    /// The pixels that carry pieces of higher layers, in reading order.
    pub added: Vec<PixelRun>,
    /// For each later picture of the layer, the pixels of `added` that are lit in it too, in
    /// reading order; empty when no later picture got one. `removed` leaves every later picture.
    pub added_later: Vec<Vec<PixelRun>>,
    /// The specks removed from this layer.
    pub specks: u32,
    /// The pieces of this layer that are joined to what lies under them; the pixels that join
    /// them are `added` on the layers below.
    pub joins: u32,
    /// Whether the layer is left out.
    pub skipped: bool,
}

/// A layer that the repair is done with.
#[derive(Debug, Clone, PartialEq)]
pub struct Repaired {
    /// Its number, counted from 0 at the lowest, skipped layers too.
    pub layer: u32,
    /// Its pixels after the repair.
    pub runs: LayerRuns,
    /// Its later pictures after the repair.
    pub later: Vec<LayerRuns>,
    /// What changed.
    pub repair: LayerRepair,
}

/// A layer that may still change or be read.
#[derive(Debug)]
struct Waiting {
    done: Repaired,
    /// Its pieces as it was taken; none where no repair reads them.
    cured: Option<Cured>,
    /// Which of those pieces can hold another: neither removed nor a grain.
    holds: Vec<bool>,
}

impl Waiting {
    fn support(&self) -> Option<(&Cured, &[bool])> {
        Some((self.cured.as_ref()?, &self.holds))
    }
}

/// Takes layers from the lowest up and repairs them, holding at most `join_layers + 1`, and
/// where empty layers are left out the last lit one before them.
#[derive(Debug)]
pub struct Repairer {
    settings: RepairSettings,
    taken: u32,
    /// The layers last taken, the newest first.
    below: VecDeque<Waiting>,
    /// The pieces of the newest lit layer that is no longer in `below`, and which of them can
    /// hold another; kept where empty layers are left out.
    floor: Option<(Cured, Vec<bool>)>,
}

impl Repairer {
    /// A repair that has taken no layer yet.
    pub fn new(settings: RepairSettings) -> Repairer {
        Repairer {
            settings,
            taken: 0,
            below: VecDeque::new(),
            floor: None,
        }
    }

    /// Takes the next layer, the first one lying on the plate, and gives the layers that can no
    /// longer change. `cured` is that layer's pieces, which joining and removing read: none
    /// where neither is on. `later` holds the layer's later pictures, each the pixels of `runs`
    /// that are lit longer.
    pub fn push(
        &mut self,
        runs: LayerRuns,
        cured: Option<Cured>,
        later: Vec<LayerRuns>,
    ) -> Vec<Repaired> {
        let holds = cured
            .as_ref()
            .map_or_else(Vec::new, |cured| vec![true; cured.pieces().len()]);
        let mut layer = Waiting {
            cured,
            done: Repaired {
                layer: self.taken,
                runs,
                later,
                repair: LayerRepair::default(),
            },
            holds,
        };
        self.taken += 1;
        self.mend(&mut layer);
        self.below.push_front(layer);
        let kept = self.settings.join_layers as usize + 1;
        let mut ready = Vec::new();
        while self.below.len() > kept {
            let Some(layer) = self.below.pop_back() else {
                break;
            };
            if self.settings.skip_empty && layer.done.runs.lit_px() > 0 {
                self.floor = layer.cured.map(|cured| (cured, layer.holds));
            }
            ready.push(self.close(layer.done));
        }
        ready
    }

    /// The layers still held, from the lowest up.
    pub fn finish(mut self) -> Vec<Repaired> {
        std::mem::take(&mut self.below)
            .into_iter()
            .rev()
            .map(|layer| self.close(layer.done))
            .collect()
    }

    /// Joins and removes the loose pieces of `layer`, the one above the newest held.
    fn mend(&mut self, layer: &mut Waiting) {
        let Some(cured) = &layer.cured else {
            return;
        };
        // The first layer lies on the plate.
        let Some((newest, holds)) = self.below.front().and_then(Waiting::support) else {
            return;
        };
        let mut rests_on = rests(cured, newest, holds);
        if rests_on.iter().all(|&rest| rest == Rest::Held) {
            return;
        }
        let gaps = self.gaps(cured, &rests_on);
        self.join(cured, &gaps, &layer.done.later);
        // Over empty layers that are left out, a piece comes down to the last lit one.
        if self.settings.skip_empty
            && self
                .below
                .front()
                .is_some_and(|newest| newest.done.runs.lit_px() == 0)
        {
            let lit = self
                .below
                .iter()
                .find(|below| below.done.runs.lit_px() > 0)
                .and_then(Waiting::support)
                .or_else(|| {
                    let floor = self.floor.as_ref();
                    floor.map(|(cured, holds)| (cured, &holds[..]))
                });
            rests_on = match lit {
                Some((lit, holds)) => rests(cured, lit, holds),
                None => vec![Rest::Held; rests_on.len()],
            };
        }
        let pixel_mm = cured.pixel_mm();
        let speck_mm2 = self.settings.speck_mm2;
        let removed: Vec<bool> = cured
            .pieces()
            .iter()
            .zip(&rests_on)
            .zip(&gaps)
            .map(|((piece, &rest), gap)| {
                speck_mm2 > 0.0
                    && rest != Rest::Held
                    && gap.is_none()
                    // The sum of the pixels may round past a limit that equals it.
                    && piece.solid_mm2(pixel_mm) <= speck_mm2 + 1e-9
            })
            .collect();
        layer.holds = rests_on
            .iter()
            .zip(&removed)
            .map(|(&rest, &removed)| !removed && rest != Rest::Grain)
            .collect();
        let repair = &mut layer.done.repair;
        repair.joins = gaps.iter().flatten().count() as u32;
        repair.specks = removed
            .iter()
            .zip(&rests_on)
            .filter(|&(&removed, &rest)| removed && rest == Rest::Loose)
            .count() as u32;
        if removed.contains(&true) {
            repair.removed = pixels_of(&layer.done.runs, cured, &removed);
            layer.done.runs = painted(&layer.done.runs, &repair.removed, |_| 0);
            for picture in &mut layer.done.later {
                *picture = painted(picture, &repair.removed, |_| 0);
            }
        }
    }

    /// For each piece of `layer`, the empty layers to fill under it: none unless it is loose, no
    /// grain, and a column over at most `join_layers` layers would hold it.
    fn gaps(&self, layer: &Cured, rests_on: &[Rest]) -> Vec<Option<usize>> {
        if self.settings.join_layers == 0 {
            return vec![None; rests_on.len()];
        }
        gaps(layer, self.below.iter().filter_map(Waiting::support))
            .into_iter()
            .zip(rests_on)
            .map(|(gap, &rest)| gap.filter(|_| rest == Rest::Loose))
            .collect()
    }

    /// Fills the empty layers under each piece of `layer` that has a gap, where the piece lies
    /// over the cured pixels under them. A filled pixel goes into each later picture in which
    /// `later`, those of the layer of the piece, has it lit.
    fn join(&mut self, layer: &Cured, gaps: &[Option<usize>], later: &[LayerRuns]) {
        let mut columns: Vec<Vec<PixelRun>> = vec![Vec::new(); self.below.len()];
        let mut later_columns: Vec<Vec<Vec<PixelRun>>> =
            vec![vec![Vec::new(); later.len()]; self.below.len()];
        for (gap, under) in self.below.iter().enumerate().skip(1) {
            let Some((under, holds)) = under.support() else {
                continue;
            };
            let column = overlap(
                layer,
                under,
                |piece| gaps[piece] == Some(gap),
                |piece| holds[piece],
            );
            for filled in &mut columns[..gap] {
                filled.extend_from_slice(&column);
            }
            for (k, picture) in later.iter().enumerate() {
                let lit = lit_in(&column, picture);
                for filled in &mut later_columns[..gap] {
                    filled[k].extend_from_slice(&lit);
                }
            }
        }
        // The pieces of a filled layer are left as they were: every pixel of a column lies under
        // the newer piece it carries, which a later piece meets first.
        let filled = self.below.iter_mut().zip(columns).zip(later_columns);
        for ((below, mut column), later_column) in filled {
            if column.is_empty() {
                continue;
            }
            let pictures = below.done.later.iter_mut().zip(later_column);
            for (k, (picture, mut lit)) in pictures.enumerate() {
                if lit.is_empty() {
                    continue;
                }
                lit.sort_by_key(|run| (run.row, run.x0));
                *picture = painted(picture, &lit, |run| run.grey);
                let added = &mut below.done.repair.added_later;
                added.resize(added.len().max(k + 1), Vec::new());
                added[k].append(&mut lit);
            }
            column.sort_by_key(|run| (run.row, run.x0));
            below.done.runs = painted(&below.done.runs, &column, |run| run.grey);
            below.done.repair.added.append(&mut column);
        }
    }

    /// A layer that nothing can change any more.
    fn close(&self, mut done: Repaired) -> Repaired {
        done.repair.added.sort_by_key(|run| (run.row, run.x0));
        let added_later = &mut done.repair.added_later;
        if !added_later.is_empty() {
            added_later.resize(done.later.len(), Vec::new());
            for added in added_later {
                added.sort_by_key(|run| (run.row, run.x0));
            }
        }
        done.repair.skipped = self.settings.skip_empty && done.runs.lit_px() == 0;
        done
    }
}

/// The layer that `repair` makes of `runs`, a layer as it was before the repair.
pub fn apply(runs: &LayerRuns, repair: &LayerRepair) -> LayerRuns {
    // A removed pixel may be added again to carry a higher piece, so the removal comes first.
    let cleared = painted(runs, &repair.removed, |_| 0);
    painted(&cleared, &repair.added, |run| run.grey)
}

/// The later pictures that `repair` makes of `later`, those of a layer as they were before the
/// repair.
pub fn apply_later(later: &[LayerRuns], repair: &LayerRepair) -> Vec<LayerRuns> {
    later
        .iter()
        .enumerate()
        .map(|(k, picture)| {
            let cleared = painted(picture, &repair.removed, |_| 0);
            let added = repair.added_later.get(k).map_or(&[][..], Vec::as_slice);
            painted(&cleared, added, |run| run.grey)
        })
        .collect()
}

/// The parts of `pixels`, which are in reading order and apart, that are lit in `picture`.
fn lit_in(pixels: &[PixelRun], picture: &LayerRuns) -> Vec<PixelRun> {
    let width = picture.width();
    let mut pixels = pixels.iter().peekable();
    let mut lit = Vec::new();
    let mut at = 0;
    for run in picture.runs() {
        let end = at + run.length;
        while let Some(&&over) = pixels.peek() {
            let row = over.row * width;
            let [from, to] = [row + over.x0, row + over.x1];
            if from >= end {
                break;
            }
            if run.grey > 0 && to > at {
                lit.push(PixelRun {
                    x0: from.max(at) - row,
                    x1: to.min(end) - row,
                    ..over
                });
            }
            if to > end {
                break;
            }
            pixels.next();
        }
        at = end;
    }
    lit
}

/// The lit pixels of `runs` that belong to the pieces of `cured` marked in `wanted`.
fn pixels_of(runs: &LayerRuns, cured: &Cured, wanted: &[bool]) -> Vec<PixelRun> {
    let width = runs.width();
    let mut spans = cured.spans().iter();
    let mut span = spans.next();
    let mut pixels = Vec::new();
    let mut at = 0;
    for run in runs.runs() {
        let end = at + run.length;
        // A run may go on into the rows below.
        while run.grey > 0 && at < end {
            let (row, x0) = (at / width, at % width);
            let x1 = width.min(x0 + (end - at));
            while span.is_some_and(|span| (span.row, span.x1) <= (row, x0)) {
                span = spans.next();
            }
            if span.is_some_and(|span| wanted[span.piece as usize]) {
                pixels.push(PixelRun {
                    row,
                    x0,
                    x1,
                    grey: run.grey,
                });
            }
            at += x1 - x0;
        }
        at = end;
    }
    pixels
}

/// The pixels, at full grey, of the pieces of `above` that `wanted` names that are cured too in
/// the pieces of `below` that `holds` names, in reading order.
fn overlap(
    above: &Cured,
    below: &Cured,
    wanted: impl Fn(usize) -> bool,
    holds: impl Fn(usize) -> bool,
) -> Vec<PixelRun> {
    let lower = below.spans();
    let mut first = 0;
    let mut pixels = Vec::new();
    for a in above
        .spans()
        .iter()
        .filter(|span| wanted(span.piece as usize))
    {
        while first < lower.len() && (lower[first].row, lower[first].x1) <= (a.row, a.x0) {
            first += 1;
        }
        for b in lower[first..]
            .iter()
            .take_while(|b| (b.row, b.x0) < (a.row, a.x1))
            .filter(|b| holds(b.piece as usize))
        {
            pixels.push(PixelRun {
                row: a.row,
                x0: a.x0.max(b.x0),
                x1: a.x1.min(b.x1),
                grey: u8::MAX,
            });
        }
    }
    pixels
}

/// `runs` with the pixels of `over`, which are in reading order and apart, set to the grey that
/// `grey` gives.
fn painted(runs: &LayerRuns, over: &[PixelRun], grey: impl Fn(&PixelRun) -> u8) -> LayerRuns {
    let width = runs.width();
    let mut over = over.iter().peekable();
    let mut out = Vec::new();
    let mut at = 0;
    for run in runs.runs() {
        let end = at + run.length;
        while at < end {
            let next = over.peek().map(|&pixels| {
                let row = pixels.row * width;
                (row + pixels.x0, row + pixels.x1, grey(pixels))
            });
            let (stop, grey) = match next {
                Some((from, to, grey)) if from <= at => (to.min(end), grey),
                Some((from, ..)) => (from.min(end), run.grey),
                None => (end, run.grey),
            };
            out.push(Run {
                length: stop - at,
                grey,
            });
            at = stop;
            if next.is_some_and(|(_, to, _)| to <= at) {
                over.next();
            }
        }
    }
    LayerRuns::from_runs(width, runs.height(), out)
}

#[cfg(test)]
mod tests;
