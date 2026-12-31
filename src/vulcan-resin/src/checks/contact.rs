// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
// Copyright (c) Encrust contributors
//! Which pieces of a layer the layer below holds.
//!
//! Source: UVtools' rule for islands, which asks for 10 cured pixels of 35 µm under a piece, or a
//! quarter of its own pixels. The first is taken as an area, so that it holds on every screen.
//! Chosen because a piece that hangs by a few pixels comes off with the peel like a loose one.

use super::pieces::{Cured, Piece};

/// A loose piece smaller than this is a grain: too small to name, but nothing to rest on, mm^2. A
/// single pixel of a coarse screen is larger than this, and a lone one is a grain too: a hard
/// edge can leave it at a model's rim where the printed layer joins it to the part.
const MIN_ISLAND_MM2: f64 = 0.01;
/// A piece that rests on this much is held, mm^2.
const HOLD_MM2: f64 = 0.012;
/// A piece that rests on this share of its own pixels is held.
const HOLD_SHARE: f64 = 0.25;

/// How a piece rests on a layer under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rest {
    /// Enough of it is cured below to hold it.
    Held,
    /// Nothing holds it.
    Loose,
    /// Nothing holds it, and it is too small to name.
    Grain,
}

/// Whether a loose `piece`, on pixels of `pixel_mm`, is a grain. It is measured on the pixels
/// that hard edges light, so that the faint pixels of a smooth edge make it no larger.
fn is_grain(piece: &Piece, pixel_mm: [f64; 2]) -> bool {
    piece.solid_mm2(pixel_mm) < MIN_ISLAND_MM2 || piece.solid_pixels <= 1
}

/// How each piece of `layer` rests on `below`, the layer under it, whose pieces that `holds`
/// marks can hold another.
pub(crate) fn rests(layer: &Cured, below: &Cured, holds: &[bool]) -> Vec<Rest> {
    let shared = shared_pixels(layer, below, |piece| holds[piece as usize]);
    held(layer, &shared)
        .into_iter()
        .zip(layer.pieces())
        .map(|(held, piece)| match held {
            true => Rest::Held,
            false if is_grain(piece, layer.pixel_mm()) => Rest::Grain,
            false => Rest::Loose,
        })
        .collect()
}

/// For each piece of `layer`, how many layers under it a column would fill to hold it: those
/// down to the first of `below`, the newest first, that has pixels which can hold under the
/// piece. None where that is the layer directly below, where the pixels there are too few to hold
/// the column, or where no layer has any.
pub(crate) fn gaps<'a>(
    layer: &Cured,
    below: impl IntoIterator<Item = (&'a Cured, &'a [bool])>,
) -> Vec<Option<usize>> {
    let count = layer.pieces().len();
    let mut gaps = vec![None; count];
    let mut found = vec![false; count];
    for (gap, (below, holds)) in below.into_iter().enumerate() {
        let shared = shared_pixels(layer, below, |piece| holds[piece as usize]);
        // A column over these pixels holds the piece as they would, lying directly under it.
        for (piece, held) in held(layer, &shared).into_iter().enumerate() {
            if shared[piece] > 0 && !found[piece] {
                found[piece] = true;
                gaps[piece] = (gap > 0 && held).then_some(gap);
            }
        }
    }
    gaps
}

/// The pixels of each piece of `above` that are cured too in a piece of `below` that `counts`, one
/// count a piece. One walk down both layers' spans.
pub(super) fn shared_pixels(
    above: &Cured,
    below: &Cured,
    counts: impl Fn(u32) -> bool,
) -> Vec<u64> {
    let (upper, lower) = (above.spans(), below.spans());
    let mut shared = vec![0; above.pieces().len()];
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
        if counts(b.piece) {
            shared[a.piece as usize] += u64::from(a.x1.min(b.x1) - a.x0.max(b.x0));
        }
        if a.x1 <= b.x1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    shared
}

/// Whether each piece of `layer` is held, resting on the `shared` pixels of the layer below.
fn held(layer: &Cured, shared: &[u64]) -> Vec<bool> {
    let [pixel_x, pixel_y] = layer.pixel_mm();
    layer
        .pieces()
        .iter()
        .zip(shared)
        .map(|(piece, &shared)| {
            shared as f64 * pixel_x * pixel_y >= HOLD_MM2
                || shared as f64 >= HOLD_SHARE * piece.lit_pixels as f64
        })
        .collect()
}
