// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! What can go wrong in drawn layers: loose islands, suction cups, trapped resin and the peel
//! force.
//!
//! The layers are read as drawn, from the lowest up, so what is found does not depend on how the
//! model or its supports were made. Positions are on the screen's picture: a mirrored screen's
//! are mirrored.

mod contact;
mod cups;
mod pieces;
mod pockets;
mod pull;

pub use cups::Cup;
pub use pieces::{Cured, cure};
pub use pockets::Pocket;

use contact::{MIN_ISLAND_MM2, held};
use cups::Cups;
use pockets::Pockets;

/// A piece of a layer that touches nothing below it.
#[derive(Debug, Clone, PartialEq)]
pub struct LooseIsland {
    /// The layer it is on, counted from 0 at the lowest.
    pub layer: u32,
    /// A pixel of the piece near its middle, millimetres from the screen's lower left corner.
    pub at_mm: [f64; 2],
    /// Its cured area, square millimetres.
    pub area_mm2: f64,
}

/// What the layers of a print hold.
#[derive(Debug, Clone, PartialEq)]
pub struct Findings {
    /// The loose islands, from the lowest layer up.
    pub islands: Vec<LooseIsland>,
    /// The suction cups holding 20 mm3 or more, however hard they pull, of the hollows that are
    /// open somewhere.
    pub cups: Vec<Cup>,
    /// The pockets of trapped resin holding 5 mm3 or more, in the order they close.
    pub pockets: Vec<Pocket>,
}

/// Takes layers from the lowest up and reads each against the one before it, the only one kept.
#[derive(Debug, Default)]
pub struct Climb {
    layers: u32,
    below: Option<Cured>,
    /// Which pieces of `below` are loose and too small to name. What rests on them alone is as
    /// loose as they are, so an island that starts as a point is found once it is large enough.
    grains: Vec<bool>,
    islands: Vec<LooseIsland>,
    cups: Cups,
    pockets: Pockets,
}

impl Climb {
    /// A climb that has taken no layer yet.
    pub fn new() -> Climb {
        Climb::default()
    }

    /// Takes the next layer, `thickness_mm` millimetres thick. The first one lies on the plate.
    pub fn push(&mut self, layer: Cured, thickness_mm: f64) {
        self.cups
            .push(self.layers, &layer, self.below.as_ref(), thickness_mm);
        self.pockets.push(
            self.layers,
            &layer,
            self.below.as_ref(),
            self.cups.of_holes(),
            thickness_mm,
        );
        let mut grains = vec![false; layer.pieces().len()];
        if let Some(below) = &self.below {
            let held = held(&layer, below, &self.grains);
            for (piece, (shape, held)) in (0..).zip(layer.pieces().iter().zip(held)) {
                if held {
                    continue;
                }
                if shape.area_mm2 < MIN_ISLAND_MM2 || shape.lit_pixels == 1 {
                    grains[piece as usize] = true;
                } else {
                    self.islands.push(LooseIsland {
                        layer: self.layers,
                        at_mm: layer.lower_left(layer.pixel_near_middle(piece)),
                        area_mm2: shape.area_mm2,
                    });
                }
            }
        }
        self.layers += 1;
        self.below = Some(layer);
        self.grains = grains;
    }

    /// What the layers taken hold. A hollow that is closed all round is a pocket of trapped resin
    /// only, since one hole cures it as a cup too.
    pub fn finish(self) -> Findings {
        let (pockets, closed) = self.pockets.found();
        Findings {
            islands: self.islands,
            cups: self.cups.found(&closed),
            pockets,
        }
    }
}

#[cfg(test)]
mod tests;
