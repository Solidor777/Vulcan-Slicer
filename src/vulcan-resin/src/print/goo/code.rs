// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The run-length code of a layer in a `.goo` file. Translated from UVtools (AGPL-3.0),
//! `LayerDef` in `GooFile.cs`.
//!
//! A magic byte, then chunks, then the complement of the sum of the chunks' bytes. The top two
//! bits of a chunk tell its kind: dark, a grey that follows in the next byte, a difference from
//! the grey before, or full. The length of a difference is one or takes a byte; that of the
//! other kinds takes 4, 12, 20 or 28 bits.

use crate::raster::{LayerRuns, Run};

/// What a layer's code opens with.
const MAGIC: u8 = 0x55;

/// The kinds of chunk, in the top two bits of its first byte.
const DARK: u8 = 0b00;
const GREY: u8 = 0b01;
const DIFFERENCE: u8 = 0b10;
const FULL: u8 = 0b11;

/// In a difference chunk: a byte with the length follows, and the difference is taken away.
const HAS_LENGTH: u8 = 0x10;
const DOWN: u8 = 0x20;

/// The largest difference a chunk holds, in its low four bits.
const MOST_DIFFERENCE: u8 = 0x0F;

/// Compresses a layer. With `differences` a run of a grey near the one before is written as its
/// difference from it, which is shorter.
pub(super) fn encode(layer: &LayerRuns, differences: bool) -> Vec<u8> {
    let mut data = vec![MAGIC];
    // The grey of the chunk before; the code starts from dark.
    let mut before = 0;
    let mut open: Option<(u8, u32)> = None;
    for run in layer.runs() {
        match &mut open {
            Some((grey, length)) if *grey == run.grey => *length += run.length,
            _ => {
                if let Some((grey, length)) = open.replace((run.grey, run.length)) {
                    push_chunk(&mut data, grey, length, before, differences);
                    before = grey;
                }
            }
        }
    }
    if let Some((grey, length)) = open {
        push_chunk(&mut data, grey, length, before, differences);
    }
    data.push(checksum(&data[1..]));
    data
}

fn push_chunk(data: &mut Vec<u8>, grey: u8, length: u32, before: u8, differences: bool) {
    let difference = grey.abs_diff(before);
    let between = !matches!(grey, 0 | 255);
    if differences && between && difference <= MOST_DIFFERENCE && length <= u32::from(u8::MAX) {
        let mut head = DIFFERENCE << 6 | difference;
        if length > 1 {
            head |= HAS_LENGTH;
        }
        if grey < before {
            head |= DOWN;
        }
        data.push(head);
        if length > 1 {
            data.push(length as u8);
        }
        return;
    }
    let kind = match grey {
        0 => DARK,
        255 => FULL,
        _ => GREY,
    };
    // How many bytes hold the bits of the length above the low four.
    let more: u8 = match length {
        0..=0xF => 0,
        0x10..=0xFFF => 1,
        0x1000..=0xF_FFFF => 2,
        _ => 3,
    };
    data.push(kind << 6 | more << 4 | (length & 0xF) as u8);
    if between {
        data.push(grey);
    }
    for byte in (0..more).rev() {
        data.push((length >> (4 + 8 * u32::from(byte))) as u8);
    }
}

fn checksum(chunks: &[u8]) -> u8 {
    !chunks.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte))
}

/// Expands the code of a layer of `pixels` pixels into runs. `None` when the magic byte or the
/// checksum is wrong, a chunk is cut short or the runs do not cover the layer exactly.
pub(super) fn decode(data: &[u8], pixels: u32) -> Option<Vec<Run>> {
    // Code too short to hold a chunk stands for a dark layer.
    if data.len() <= 3 {
        return Some(vec![Run {
            length: pixels,
            grey: 0,
        }]);
    }
    let (&magic, rest) = data.split_first()?;
    let (&sum, chunks) = rest.split_last()?;
    if magic != MAGIC || sum != checksum(chunks) {
        return None;
    }
    let mut runs = Vec::new();
    let mut bytes = chunks.iter().copied();
    let mut grey: u8 = 0;
    let mut left = pixels;
    while let Some(head) = bytes.next() {
        let kind = head >> 6;
        let length = if kind == DIFFERENCE {
            let difference = head & MOST_DIFFERENCE;
            grey = if head & DOWN == 0 {
                grey.wrapping_add(difference)
            } else {
                grey.wrapping_sub(difference)
            };
            if head & HAS_LENGTH == 0 {
                1
            } else {
                u32::from(bytes.next()?)
            }
        } else {
            grey = match kind {
                DARK => 0,
                FULL => 255,
                _ => bytes.next()?,
            };
            let mut above = 0;
            for _ in 0..(head >> 4 & 0b11) {
                above = above << 8 | u32::from(bytes.next()?);
            }
            above << 4 | u32::from(head & 0xF)
        };
        if length == 0 {
            return None;
        }
        left = left.checked_sub(length)?;
        runs.push(Run { length, grey });
    }
    (left == 0).then_some(runs)
}
