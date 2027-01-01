// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The code of a layer in the `.cxdlpv4` files of the HALOT-X1: row by row, pairs of pixels in 8
//! greys, each pair with the number of its further repeats in the row. Translated from UVtools
//! (AGPL-3.0), `PixelPairRleCodec.cs`.

use crate::raster::{LayerRuns, Run};

/// The bit that marks a pair; a byte without it is seven bits of a number of repeats.
const PAIR: u8 = 0x80;

/// The bit that no pair has.
const UNUSED: u8 = 0x40;

/// The least grey that has a code of its own above dark.
pub(super) const LEAST_GREY: u8 = 32;

/// The grey that reading a layer gives for a pixel written as `grey`: one of eight, and a lit one
/// at least the lowest lit one.
pub(super) fn nearest_grey(grey: u8) -> u8 {
    expanded(code_of(grey.max(1)))
}

/// The three bits of `grey`.
fn code_of(grey: u8) -> u8 {
    (grey >> 5).max(u8::from(grey > 0))
}

/// The grey of the three bits `code`.
fn expanded(code: u8) -> u8 {
    code << 5 | code << 2 | code >> 1
}

/// Compresses a layer of an even number of pixels a row.
pub(super) fn encode(layer: &LayerRuns) -> Vec<u8> {
    let width = layer.width();
    let mut rest = layer.runs();
    let mut run = Run { length: 0, grey: 0 };
    let mut data = Vec::new();
    for _ in 0..layer.height() {
        // The pair that is still counting, and the left pixel that waits for its right one.
        let mut open: Option<(u8, u32)> = None;
        let mut left = None;
        let mut x = 0;
        while x < width {
            if run.length == 0 {
                run = rest.next().unwrap_or(Run {
                    length: width - x,
                    grey: 0,
                });
            }
            let mut taken = run.length.min(width - x);
            x += taken;
            run.length -= taken;
            let code = code_of(run.grey);
            if taken > 0
                && let Some(first) = left.take()
            {
                count(&mut data, &mut open, first | code << 3, 1);
                taken -= 1;
            }
            if taken > 1 {
                count(&mut data, &mut open, code | code << 3, taken / 2);
            }
            if taken % 2 == 1 {
                left = Some(code);
            }
        }
        if let Some((pair, times)) = open {
            push_pair(&mut data, pair, times);
        }
    }
    data
}

/// Counts `times` of `pair` on, writing the one before it when it differs.
fn count(data: &mut Vec<u8>, open: &mut Option<(u8, u32)>, pair: u8, times: u32) {
    match open {
        Some((held, counted)) if *held == pair => *counted += times,
        _ => {
            if let Some((held, counted)) = open.replace((pair, times)) {
                push_pair(data, held, counted);
            }
        }
    }
}

/// The pair, then its further repeats in groups of seven bits, the highest first.
fn push_pair(data: &mut Vec<u8>, pair: u8, times: u32) {
    data.push(PAIR | pair);
    let repeats = times - 1;
    let bits = u32::BITS - repeats.leading_zeros();
    for group in (0..bits.div_ceil(7)).rev() {
        data.push((repeats >> (group * 7)) as u8 & !PAIR);
    }
}

/// The runs of a screen of `pixels` that `data` holds. `None` when it is not a whole layer of this
/// code: no pair where one belongs, a run past its row, or more or fewer rows than the screen has.
pub(super) fn decode(data: &[u8], pixels: [u32; 2]) -> Option<Vec<Run>> {
    let [width, height] = pixels;
    if width % 2 != 0 {
        return None;
    }
    let pairs_a_row = u64::from(width / 2);
    let pairs = pairs_a_row * u64::from(height);
    let mut runs: Vec<Run> = Vec::new();
    let mut push = |length: u32, grey: u8| match runs.last_mut() {
        Some(last) if last.grey == grey => last.length += length,
        _ => runs.push(Run { length, grey }),
    };
    let mut at = 0;
    let mut bytes = data.iter().copied().peekable();
    while let Some(head) = bytes.next() {
        if head & PAIR == 0 || head & UNUSED != 0 || at >= pairs {
            return None;
        }
        let left_in_row = pairs_a_row - at % pairs_a_row;
        let mut repeats = 0;
        while let Some(group) = bytes.next_if(|byte| byte & PAIR == 0) {
            repeats = repeats << 7 | u64::from(group);
            if repeats >= left_in_row {
                return None;
            }
        }
        let times = repeats as u32 + 1;
        let [left, right] = [head & 7, head >> 3 & 7].map(expanded);
        if left == right {
            push(times * 2, left);
        } else {
            for _ in 0..times {
                push(1, left);
                push(1, right);
            }
        }
        at += u64::from(times);
    }
    (at == pairs).then_some(runs)
}
