// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Which parts of a layer lean further out over the layers below than an angle allows.
//!
//! Source: Encrust, which takes the difference of layers over a millimetre of rise as well as over
//! one layer. Chosen because one layer of rise hides a lean of 45 degrees under a single cell,
//! where a millimetre turns it into ten, and because it needs no normals, which broken meshes give
//! wrongly.

use std::cell::OnceCell;

use super::field::{Field, Grid};

/// How far down the layers a lean is measured over, millimetres.
pub(super) const REFERENCE_RISE_MM: f32 = 1.0;

/// The pieces of `layer` that `below` does not have and that grow out of what it does have.
pub(super) fn ledges(layer: &Field, below: &Field) -> Vec<Field> {
    // A wall standing on itself adds no underside, which is most of most models and
    // costs one pass over the spans.
    let fresh = layer.without(below);
    if fresh.is_empty() {
        return Vec::new();
    }
    let carried = layer.without(&fresh);
    let mut pieces = fresh.pieces();
    pieces.retain(|piece| piece.adjoins(&carried));
    pieces
}

/// One layer and what its lean is measured against.
pub(super) struct Rise<'a> {
    pub layer: &'a Field,
    /// The layer under it.
    pub below: &'a Field,
    /// The layer `rise_mm` under it.
    pub reference: &'a Field,
    /// The layer's [`ledges`].
    pub ledges: &'a [Field],
    pub rise_mm: f32,
    pub layer_mm: f32,
    pub grid: Grid,
}

impl Rise<'_> {
    /// For each of `pieces`, which are overhangs of this layer, the cells the layer adds within
    /// `min_mm` of it, itself among them: a face reaches on to what holds it, where no lean is
    /// left to measure. No cell is given twice.
    pub fn reached(&self, pieces: &[Field], min_mm: f32) -> Vec<Field> {
        let fresh = self.layer.without(self.below);
        let step = self.grid.cells_of(min_mm);
        let mut taken = Field::default();
        pieces
            .iter()
            .map(|piece| {
                let near = fresh
                    .without(&fresh.uncarried_by(piece, step))
                    .without(&taken);
                taken = taken.with(&near);
                near
            })
            .collect()
    }

    /// The pieces that lean past `from_deg` from the vertical and not past `to_deg`; 90 degrees
    /// takes in a level face. A piece narrower than `min_mm` counts only where the band the layer
    /// leans out by over the rise is wider than that.
    pub fn overhangs(&self, [from_deg, to_deg]: [f32; 2], min_mm: f32) -> Vec<Field> {
        if self.ledges.is_empty() {
            return Vec::new();
        }
        let cells = |rise_mm: f32, deg: f32| self.grid.cells_of(rise_mm * deg.to_radians().tan());
        let reach = cells(self.rise_mm, from_deg);
        // What one layer may step out by on its own: a lean is measured over a rise, but a
        // ledge that appears in a single layer is no lean, it is a shelf over nothing.
        let step = self.grid.cells_of(min_mm);
        let wide = |piece: &Field| across_mm(piece, self.grid) >= min_mm;
        // A lean just past the angle puts out a sliver a layer, which the grid breaks into bits:
        // a bit is worth a support when the band its layer leans out by over the rise is.
        let bands = OnceCell::new();
        let worth = |piece: &Field| {
            wide(piece)
                || bands
                    .get_or_init(|| {
                        let mut bands = self.layer.uncarried_by(self.reference, reach).pieces();
                        bands.retain(&wide);
                        bands
                    })
                    .iter()
                    .any(|band| band.adjoins(piece))
        };
        self.ledges
            .iter()
            .flat_map(|ledge| {
                let leaning = ledge
                    .uncarried_by(self.reference, reach)
                    .with(&ledge.uncarried_by(self.below, step));
                if to_deg >= 90.0 {
                    return leaning.pieces();
                }
                // What is flatter than the range, over the rise or within this one layer, takes
                // with it the cells between it and what carries it. The cell added for one layer
                // is what the grid rounds by.
                let most = cells(self.rise_mm, to_deg);
                let flatter = ledge
                    .uncarried_by(self.reference, most)
                    .with(&ledge.uncarried_by(self.below, cells(self.layer_mm, to_deg) + 1));
                leaning.uncarried_by(&flatter, most).pieces()
            })
            .filter(worth)
            .collect()
    }
}

/// The longer side of a piece's bounding box, millimetres.
fn across_mm(piece: &Field, grid: Grid) -> f32 {
    piece.bounds().map_or(0.0, |(min, max)| {
        grid.millimetres_of((max[0] - min[0] + 1).max(max[1] - min[1] + 1))
    })
}
