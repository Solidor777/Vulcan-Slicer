// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
// Translated from UVtools (AGPL-3.0-only)
//! The layer code of the Photon S: a layer is a stack of pictures of lit and dark pixels, each cut
//! at a higher grey, and a pixel's grey is the number of pictures it is lit in. After
//! `BitPlaneRle` and `EncodePWS` of UVtools, chosen because it is what the source writes for
//! this printer.

use crate::raster::{LayerRuns, Run};

/// The pictures a layer is made of when written.
pub(super) const PLANES: u8 = 8;

/// The least grey that is lit in a picture, the threshold of the first.
pub(super) const LEAST_GREY: u8 = (255 / (PLANES as u32 + 1) + 1) as u8;

/// The most pixels one byte of a picture covers.
const MAX_RUN: u32 = 125;

/// The bit that says the pixels of a byte are lit.
const LIT: u8 = 0x80;

/// The grey nearest to `grey` that reading the pictures of a layer can give for a lit pixel.
pub(super) fn nearest_grey(grey: u8) -> u8 {
    let count = ((u16::from(grey) + 16) / 32).max(1);
    (count * 32 - 1) as u8
}

/// Compresses a layer into [`PLANES`] pictures, one after another. Picture `level`, counted from 1,
/// lights the pixels of at least grey `255 * level / (PLANES + 1) + 1`.
pub(super) fn encode(layer: &LayerRuns) -> Vec<u8> {
    let mut data = Vec::new();
    for level in 1..=u32::from(PLANES) {
        let threshold = 255 * level / (u32::from(PLANES) + 1) + 1;
        let mut open: Option<(bool, u32)> = None;
        for run in layer.runs() {
            let lit = u32::from(run.grey) >= threshold;
            match &mut open {
                Some((state, length)) if *state == lit => *length += run.length,
                _ => {
                    if let Some((state, length)) = open.replace((lit, run.length)) {
                        push_run(&mut data, state, length);
                    }
                }
            }
        }
        if let Some((state, length)) = open {
            push_run(&mut data, state, length);
        }
    }
    data
}

fn push_run(data: &mut Vec<u8>, lit: bool, mut length: u32) {
    let flag = if lit { LIT } else { 0 };
    while length > 0 {
        let take = length.min(MAX_RUN);
        data.push(take as u8 | flag);
        length -= take;
    }
}

/// Expands `planes` pictures of `pixels` pixels each into runs of 8-bit grey. `None` when the
/// data does not fill the pictures exactly up to the end of the last one.
pub(super) fn decode(data: &[u8], planes: u8, pixels: u32) -> Option<Vec<Run>> {
    // A byte covers at most `MAX_RUN` pixels, so shorter data cannot fill the pictures. Asking
    // this first keeps a broken size from claiming more memory than the data justifies.
    let least = u64::from(planes) * u64::from(pixels.div_ceil(MAX_RUN));
    if planes == 0 || (data.len() as u64) < least {
        return None;
    }
    let pixels = pixels as usize;
    let mut counts = vec![0u8; pixels];
    let mut bytes = data.iter();
    for _ in 0..planes {
        let mut pixel = 0;
        while pixel < pixels {
            let &byte = bytes.next()?;
            let end = pixel + usize::from(byte & !LIT);
            let covered = counts.get_mut(pixel..end)?;
            if byte & LIT != 0 {
                covered
                    .iter_mut()
                    .for_each(|count| *count = count.saturating_add(1));
            }
            pixel = end;
        }
    }
    let step = 256 / u32::from(planes);
    Some(
        counts
            .chunk_by(|a, b| a == b)
            .map(|same| Run {
                length: same.len() as u32,
                grey: (u32::from(same[0]) * step).saturating_sub(1).min(255) as u8,
            })
            .collect(),
    )
}
