// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Trapped resin: empty space that no way through empty pixels joins to the outside.
//!
//! Source: Encrust's trapped resin scan, for its rule: empty runs of neighbouring layers that
//! share a pixel are one space, and a space that ends without having reached the outside is a
//! pocket. Chosen because it reads the layers once, from the lowest up, and holds only the
//! spaces still growing. The empty space round a layer's pieces is the outside, so only the
//! layer's holes are followed, joined with union-find.

use std::collections::HashSet;

use super::cups::open_beside;
use super::pieces::{Cured, Roots};

/// A pocket holding less than this is a droplet the wash takes out, mm^3.
const MIN_POCKET_MM3: f64 = 5.0;

/// Resin closed in on every side, which cannot run out.
#[derive(Debug, Clone, PartialEq)]
pub struct Pocket {
    /// Its lowest layer, counted from 0 at the lowest.
    pub layer: u32,
    /// A point inside it on that layer, millimetres from the screen's lower left corner.
    pub at_mm: [f64; 2],
    /// The resin it holds, cubic millimetres.
    pub volume_mm3: f64,
}

/// An empty space that the next layer may continue.
#[derive(Debug, Clone)]
struct Space {
    /// Whether it has a way to the outside.
    open: bool,
    volume_mm3: f64,
    layer: u32,
    at_mm: [f64; 2],
    /// The pixels of the hole on `layer` that `at_mm` is in.
    pixels: u64,
    /// The numbers of the suction cups that are part of it.
    cups: Vec<u32>,
}

impl Space {
    /// A space that begins on `layer` and holds nothing yet.
    fn on(layer: u32) -> Space {
        Space {
            open: false,
            volume_mm3: 0.0,
            layer,
            at_mm: [0.0; 2],
            pixels: 0,
            cups: Vec::new(),
        }
    }

    /// Makes two spaces one. The point is that of the lower one, or of the larger hole where
    /// both begin on one layer.
    fn join(&mut self, other: &Space) {
        self.open |= other.open;
        self.volume_mm3 += other.volume_mm3;
        self.cups.extend(&other.cups);
        if other.layer < self.layer || (other.layer == self.layer && other.pixels > self.pixels) {
            (self.layer, self.at_mm, self.pixels) = (other.layer, other.at_mm, other.pixels);
        }
    }
}

/// The empty spaces still growing and the pockets closed so far.
#[derive(Debug, Default)]
pub(super) struct Pockets {
    spaces: Vec<Space>,
    /// The space of each hole of the layer below.
    of_hole: Vec<usize>,
    closed: Vec<Pocket>,
    /// The suction cups that are part of a closed pocket.
    closed_cups: HashSet<u32>,
}

impl Pockets {
    /// Reads the holes of layer `index`, `thickness_mm` thick, against the layer under it.
    /// Where there is none, the film is under the holes and they are open. `cups` has the suction
    /// cup of each hole.
    pub(super) fn push(
        &mut self,
        index: u32,
        layer: &Cured,
        below: Option<&Cured>,
        cups: impl Iterator<Item = Option<u32>>,
        thickness_mm: f64,
    ) {
        let holes = layer.holes();
        // The spaces from below, then this layer's holes.
        let old = self.spaces.len();
        let mut spaces = std::mem::take(&mut self.spaces);
        spaces.resize(old + holes.count(), Space::on(index));
        for (space, cup) in spaces[old..].iter_mut().zip(cups) {
            space.cups.extend(cup);
        }
        let mut roots = Roots::new(spaces.len());

        // How far the pixel taken for each hole is from the hole's middle, squared, pixels.
        let mut nearest = vec![f64::INFINITY; holes.count()];
        let [pixel_x, pixel_y] = layer.pixel_mm();
        for gap in holes.gaps() {
            let hole = old + gap.hole as usize;
            let open = match below {
                Some(below) => open_beside(gap, below, |under| {
                    roots.union(self.of_hole[under as usize], hole);
                }),
                None => true,
            };
            let (pixels, [middle_x, middle_y]) = holes.middle(gap.hole);
            let column = middle_x
                .floor()
                .clamp(f64::from(gap.x0), f64::from(gap.x1 - 1));
            let [x, y] = [column + 0.5, f64::from(gap.row) + 0.5];
            let distance = (x - middle_x).powi(2) + (y - middle_y).powi(2);
            let space = &mut spaces[hole];
            space.open |= open;
            space.volume_mm3 += f64::from(gap.x1 - gap.x0) * pixel_x * pixel_y * thickness_mm;
            if distance < nearest[gap.hole as usize] {
                nearest[gap.hole as usize] = distance;
                space.pixels = pixels;
                space.at_mm = layer.lower_left([x * pixel_x, y * pixel_y]);
            }
        }
        for gap in below.iter().flat_map(|below| below.holes().gaps()) {
            if open_beside(gap, layer, |_| {}) {
                spaces[self.of_hole[gap.hole as usize]].open = true;
            }
        }

        for index in 0..spaces.len() {
            let root = roots.root(index);
            if root != index {
                let space = spaces[index].clone();
                spaces[root].join(&space);
            }
        }

        // The spaces a hole of this layer is part of grow on; the others have ended.
        let mut kept = vec![usize::MAX; spaces.len()];
        self.of_hole = (old..spaces.len())
            .map(|hole| {
                let root = roots.root(hole);
                if kept[root] == usize::MAX {
                    kept[root] = self.spaces.len();
                    self.spaces.push(spaces[root].clone());
                }
                kept[root]
            })
            .collect();
        for (index, space) in spaces.iter().enumerate().take(old) {
            let ended = roots.root(index) == index && kept[index] == usize::MAX;
            if ended && !space.open && space.volume_mm3 >= MIN_POCKET_MM3 {
                self.closed_cups.extend(&space.cups);
                self.closed.push(Pocket {
                    layer: space.layer,
                    at_mm: space.at_mm,
                    volume_mm3: space.volume_mm3,
                });
            }
        }
    }

    /// Every pocket closed, and the suction cups that are part of one. A space still growing
    /// reaches the last layer, so it is open above.
    pub(super) fn found(self) -> (Vec<Pocket>, HashSet<u32>) {
        (self.closed, self.closed_cups)
    }
}
