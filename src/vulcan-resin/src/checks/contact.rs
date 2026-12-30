// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Which pieces of a layer touch the layer below.

use super::pieces::Cured;

/// A loose piece smaller than this is a grain: too small to name, but nothing to rest on, mm^2. A
/// single pixel of a coarse screen is larger than this, and a lone one is a grain too: a hard
/// edge can leave it at a model's rim where the printed layer joins it to the part.
pub(super) const MIN_ISLAND_MM2: f64 = 0.01;

/// Whether each piece of `above` shares a pixel with a piece of the layer `below` it that is none
/// of the `grains`, one flag a piece. One walk down both layers' spans.
pub(super) fn held(above: &Cured, below: &Cured, grains: &[bool]) -> Vec<bool> {
    let (upper, lower) = (above.spans(), below.spans());
    let mut held = vec![false; above.pieces().len()];
    let (mut i, mut j) = (0, 0);
    while i < upper.len() && j < lower.len() {
        let (a, b) = (upper[i], lower[j]);
        if (a.row, a.x1) <= (b.row, b.x0) {
            i += 1;
            continue;
        }
        if (b.row, b.x1) <= (a.row, a.x0) {
            j += 1;
            continue;
        }
        held[a.piece as usize] |= !grains[b.piece as usize];
        if a.x1 <= b.x1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    held
}
