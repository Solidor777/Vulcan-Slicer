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
use std::ops::Range;

use super::cups::open_beside;
use super::extent::{Cells, Extent};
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
    /// The layers it is on.
    pub layers: Range<u32>,
    /// The middle of a dark pixel inside it on its first layer, millimetres from the screen's
    /// lower left corner.
    pub low_mm: [f64; 2],
    /// The same on its last layer.
    pub high_mm: [f64; 2],
    /// The cells it reaches into.
    pub extent: Extent,
}

/// An empty space that the next layer may continue.
#[derive(Debug)]
struct Space {
    /// Whether it has a way to the outside.
    open: bool,
    volume_mm3: f64,
    layer: u32,
    at_mm: [f64; 2],
    /// The pixels of the hole on `layer` that `at_mm` is in.
    pixels: u64,
    /// The highest layer it is on.
    top: u32,
    /// A point inside it on `top`.
    high_mm: [f64; 2],
    /// The pixels of the hole on `top` that `high_mm` is in.
    high_pixels: u64,
    /// The cells it reaches into, kept only while it is closed.
    extent: Extent,
    /// The numbers of the suction cups that are part of it.
    cups: Vec<u32>,
}

impl Space {
    /// A space that begins on `layer` and holds nothing yet.
    fn on(layer: u32, cells: Cells) -> Space {
        Space {
            open: false,
            volume_mm3: 0.0,
            layer,
            at_mm: [0.0; 2],
            pixels: 0,
            top: layer,
            high_mm: [0.0; 2],
            high_pixels: 0,
            extent: Extent::new(cells),
            cups: Vec::new(),
        }
    }

    /// Makes two spaces one. The point is that of the lower one, or of the larger hole where
    /// both begin on one layer; the high point likewise of the higher one.
    fn join(&mut self, other: Space) {
        self.open |= other.open;
        self.volume_mm3 += other.volume_mm3;
        self.cups.extend(&other.cups);
        if other.layer < self.layer || (other.layer == self.layer && other.pixels > self.pixels) {
            (self.layer, self.at_mm, self.pixels) = (other.layer, other.at_mm, other.pixels);
        }
        if (other.top, other.high_pixels) > (self.top, self.high_pixels) {
            (self.top, self.high_mm, self.high_pixels) =
                (other.top, other.high_mm, other.high_pixels);
        }
        self.extent.join(other.extent);
    }
}

/// The empty spaces still growing and the pockets closed so far.
#[derive(Debug)]
pub(super) struct Pockets {
    cells: Cells,
    spaces: Vec<Space>,
    /// The space of each hole of the layer below.
    of_hole: Vec<usize>,
    closed: Vec<Pocket>,
    /// The suction cups that are part of a closed pocket.
    closed_cups: HashSet<u32>,
}

impl Pockets {
    pub(super) fn new(cells: Cells) -> Pockets {
        Pockets {
            cells,
            spaces: Vec::new(),
            of_hole: Vec::new(),
            closed: Vec::new(),
            closed_cups: HashSet::new(),
        }
    }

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
        let cells = self.cells;
        spaces.resize_with(old + holes.count(), || Space::on(index, cells));
        for ((space, cup), (number, inner)) in spaces[old..]
            .iter_mut()
            .zip(cups)
            .zip((0..).zip(holes.inner_pixels()))
        {
            space.cups.extend(cup);
            space.at_mm = layer.pixel_centre(inner);
            space.high_mm = space.at_mm;
            space.pixels = holes.middle(number).0;
            space.high_pixels = space.pixels;
        }
        let mut roots = Roots::new(spaces.len());

        let [pixel_x, pixel_y] = layer.pixel_mm();
        for gap in holes.gaps() {
            let hole = old + gap.hole as usize;
            let open = match below {
                Some(below) => open_beside(gap, below, |under| {
                    roots.union(self.of_hole[under as usize], hole);
                }),
                None => true,
            };
            let space = &mut spaces[hole];
            space.open |= open;
            space.volume_mm3 += f64::from(gap.x1 - gap.x0) * pixel_x * pixel_y * thickness_mm;
        }
        for gap in below.iter().flat_map(|below| below.holes().gaps()) {
            if open_beside(gap, layer, |_| {}) {
                spaces[self.of_hole[gap.hole as usize]].open = true;
            }
        }

        for index in 0..spaces.len() {
            let root = roots.root(index);
            if root != index {
                let space = std::mem::replace(&mut spaces[index], Space::on(0, cells));
                spaces[root].join(space);
            }
        }

        // The spaces a hole of this layer is part of grow on; the others have ended.
        let mut kept = vec![usize::MAX; spaces.len()];
        self.of_hole = (old..spaces.len())
            .map(|hole| {
                let root = roots.root(hole);
                if kept[root] == usize::MAX {
                    kept[root] = self.spaces.len();
                    let space = std::mem::replace(&mut spaces[root], Space::on(0, cells));
                    self.spaces.push(space);
                }
                kept[root]
            })
            .collect();
        // An open space is never a pocket, so its cells are dropped.
        for space in self.spaces.iter_mut().filter(|space| space.open) {
            space.extent = Extent::new(cells);
        }
        let mut runs: Vec<(usize, (u32, u32, u32))> = holes
            .gaps()
            .iter()
            .map(|gap| (self.of_hole[gap.hole as usize], (gap.row, gap.x0, gap.x1)))
            .filter(|&(space, _)| !self.spaces[space].open)
            .collect();
        runs.sort_by_key(|&(space, _)| space);
        for of_one in runs.chunk_by(|a, b| a.0 == b.0) {
            let space = &mut self.spaces[of_one[0].0];
            space.extent.add(index, of_one.iter().map(|&(_, run)| run));
        }
        for (index, space) in spaces.into_iter().enumerate().take(old) {
            let ended = roots.root(index) == index && kept[index] == usize::MAX;
            if ended && !space.open && space.volume_mm3 >= MIN_POCKET_MM3 {
                self.closed_cups.extend(&space.cups);
                self.closed.push(Pocket {
                    layer: space.layer,
                    at_mm: space.at_mm,
                    volume_mm3: space.volume_mm3,
                    layers: space.layer..space.top + 1,
                    low_mm: space.at_mm,
                    high_mm: space.high_mm,
                    extent: space.extent,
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
