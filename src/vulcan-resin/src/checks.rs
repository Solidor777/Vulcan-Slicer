// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! What can go wrong in drawn layers: loose islands, overhangs, suction cups, trapped resin and
//! the peel force.
//!
//! The layers are read as drawn, from the lowest up, so what is found does not depend on how the
//! model or its supports were made. Positions are on the screen's picture: a mirrored screen's
//! are mirrored.

mod contact;
mod figures;
pub use figures::{Changes, LayerFigure, RiskLevel, changes, risk_level};
mod cups;
mod extent;
mod outline;
mod overhangs;
mod pieces;
mod pockets;
mod pull;
mod volume;

use std::collections::VecDeque;
use std::ops::Range;

pub use cups::Cup;
pub use extent::{CellRun, Cells, Extent};
pub use outline::{PieceOutline, borders, outlines, triangles};
pub use overhangs::{Beyond, Contacts, Overhang};
pub use pieces::{Cured, cure};
pub use pockets::Pocket;
pub use volume::{Grip, PullVolume};

pub(crate) use contact::{Rest, gaps, rests};
use cups::Cups;
use overhangs::Overhangs;
use pockets::Pockets;

/// How many layers under the one being read are kept: an island with up to one fewer empty
/// layers under it is told how many.
const KEPT: usize = 3;

/// A piece of a layer that nothing below holds.
#[derive(Debug, Clone, PartialEq)]
pub struct LooseIsland {
    /// The layers it is on, counted from 0 at the lowest.
    pub layers: Range<u32>,
    /// A pixel of the piece near its middle, millimetres from the screen's lower left corner.
    pub at_mm: [f64; 2],
    /// Its cured area, square millimetres.
    pub area_mm2: f64,
    /// The empty layers, 1 or 2, under it that a column would have to fill to hold it; none
    /// where it rests on some pixel or no such column would hold it.
    pub gap_layers: Option<u32>,
    /// The layers that cure nothing, directly under it or under the grains it grew from, where it
    /// would be held if they were left out.
    pub over_empty: Option<Range<u32>>,
    /// The cells it reaches into.
    pub extent: Extent,
}

/// What the layers of a print hold.
#[derive(Debug, Clone, PartialEq)]
pub struct Findings {
    /// The loose islands, from the lowest layer up.
    pub islands: Vec<LooseIsland>,
    /// The parts of held pieces that reach too far past the layer below, from the lowest layer
    /// up.
    pub overhangs: Vec<Overhang>,
    /// The suction cups holding 20 mm3 or more, however hard they pull, of the hollows that are
    /// open somewhere.
    pub cups: Vec<Cup>,
    /// The pockets of trapped resin holding 5 mm3 or more, in the order they close.
    pub pockets: Vec<Pocket>,
    /// For each layer, whether it cures anything.
    pub lit: Vec<bool>,
}

/// Takes layers from the lowest up and reads each against those just before it, the only ones
/// kept.
#[derive(Debug)]
pub struct Climb {
    cells: Cells,
    lit: Vec<bool>,
    /// The layers last taken, the newest first, each with which of its pieces can hold another.
    /// A grain cannot, so an island that starts as a point is found once it is large enough.
    below: VecDeque<(Cured, Vec<bool>)>,
    /// The newest lit layer that `below` has let go of, with which of its pieces can hold
    /// another.
    floor: Option<(Cured, Vec<bool>)>,
    /// Where the newest layer lies over empty layers, directly or over grains that do: those
    /// layers, and which of its pieces could hold another if they were left out.
    lowered: Option<(Range<u32>, Vec<bool>)>,
    islands: Vec<LooseIsland>,
    overhangs: Overhangs,
    cups: Cups,
    pockets: Pockets,
}

impl Climb {
    /// A climb that has taken no layer yet, of layers whose pixels are `pixel_mm` millimetres
    /// along x and y and which are `layer_mm` millimetres thick.
    pub fn new(pixel_mm: [f64; 2], layer_mm: f64) -> Climb {
        let cells = Cells::of(pixel_mm, layer_mm);
        Climb {
            cells,
            lit: Vec::new(),
            below: VecDeque::new(),
            floor: None,
            lowered: None,
            islands: Vec::new(),
            overhangs: Overhangs::new(cells),
            cups: Cups::new(cells),
            pockets: Pockets::new(cells),
        }
    }

    /// The layer last taken, which the next one lies on.
    pub fn newest(&self) -> Option<&Cured> {
        self.below.front().map(|(layer, _)| layer)
    }

    /// How many layers have been taken.
    pub fn taken(&self) -> u32 {
        self.lit.len() as u32
    }

    /// Takes the next layer, `thickness_mm` millimetres thick, and what it cures beyond the reach
    /// of the [`newest`](Climb::newest) one. The first layer lies on the plate.
    pub fn push(&mut self, layer: Cured, beyond: Beyond, thickness_mm: f64) {
        let index = self.lit.len() as u32;
        self.cups.push(
            index,
            &layer,
            self.below.front().map(|(layer, _)| layer),
            thickness_mm,
        );
        self.pockets.push(
            index,
            &layer,
            self.below.front().map(|(layer, _)| layer),
            self.cups.of_holes(),
            thickness_mm,
        );
        let lowered = self.lowered(&layer);
        let mut holds = vec![true; layer.pieces().len()];
        if let Some((below, below_holds)) = self.below.front() {
            let rests = rests(&layer, below, below_holds);
            let held = |piece: u32| rests[piece as usize] == Rest::Held;
            self.overhangs.push(index, beyond, held, layer.pixel_mm());
            let mut loose = Vec::new();
            for (piece, rest) in (0..).zip(&rests) {
                match rest {
                    Rest::Held => {}
                    Rest::Grain => holds[piece as usize] = false,
                    Rest::Loose => loose.push(piece),
                }
            }
            self.islands(index, &layer, &loose, lowered.as_ref());
        }
        // Only a grain holds what is above it in one case and not in the other.
        self.lowered = lowered
            .filter(|_| holds.contains(&false))
            .map(|(empty, rests)| {
                let holds = rests.iter().map(|&rest| rest != Rest::Grain);
                (empty, holds.collect())
            });
        self.lit.push(!layer.pieces().is_empty());
        self.below.push_front((layer, holds));
        if self.below.len() > KEPT
            && let Some(gone) = self.below.pop_back()
            && !gone.0.pieces().is_empty()
        {
            self.floor = Some(gone);
        }
    }

    /// How the pieces of `layer`, the next one, would rest if the empty layers under it were left
    /// out, with those layers; none where no empty layer lies under it or under the
    /// grains it rests on. What is above them comes down to the last lit layer, or the plate.
    fn lowered(&self, layer: &Cured) -> Option<(Range<u32>, Vec<Rest>)> {
        let (newest, _) = self.below.front()?;
        if !newest.pieces().is_empty() {
            let (empty, holds) = self.lowered.as_ref()?;
            return Some((empty.clone(), rests(layer, newest, holds)));
        }
        let last_lit = self.lit.iter().rposition(|&lit| lit);
        let from = last_lit.map_or(0, |lit| lit as u32 + 1);
        let under = self
            .below
            .iter()
            .find(|(below, _)| !below.pieces().is_empty())
            .or(self.floor.as_ref());
        let rests = match under {
            Some((under, holds)) => rests(layer, under, holds),
            None => vec![Rest::Held; layer.pieces().len()],
        };
        Some((from..self.lit.len() as u32, rests))
    }

    /// Records the `loose` pieces of layer `index` as islands.
    fn islands(
        &mut self,
        index: u32,
        layer: &Cured,
        loose: &[u32],
        lowered: Option<&(Range<u32>, Vec<Rest>)>,
    ) {
        if loose.is_empty() {
            return;
        }
        let below = self.below.iter().map(|(layer, holds)| (layer, &holds[..]));
        let gaps = gaps(layer, below);
        for &piece in loose {
            let number = piece as usize;
            let mut extent = Extent::new(self.cells);
            let spans = layer.spans().iter().filter(|span| span.piece == piece);
            extent.add(index, spans.map(|span| (span.row, span.x0, span.x1)));
            self.islands.push(LooseIsland {
                layers: index..index + 1,
                at_mm: layer.lower_left(layer.pixel_near_middle(piece)),
                area_mm2: layer.pieces()[number].area_mm2,
                gap_layers: gaps[number].map(|gap| gap as u32),
                over_empty: lowered
                    .filter(|(_, rests)| rests[number] == Rest::Held)
                    .map(|(empty, _)| empty.clone()),
                extent,
            });
        }
    }

    /// What the layers taken hold. A hollow that is closed all round is a pocket of trapped resin
    /// only, since one hole cures it as a cup too.
    pub fn finish(self) -> Findings {
        let (pockets, closed) = self.pockets.found();
        Findings {
            islands: self.islands,
            overhangs: self.overhangs.found(),
            cups: self.cups.found(&closed),
            pockets,
            lit: self.lit,
        }
    }
}

#[cfg(test)]
mod tests;
