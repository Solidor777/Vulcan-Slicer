// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
// Translated from UVtools (AGPL-3.0-only)
//! The codes inside a `.ctb` file: the runs of a layer in 128 greys (`CtbRleCodec`), the
//! scrambling over them (`LayerRleCryptBuffer` and `XorKeystream`) and the runs of a picture in
//! 15-bit colours (`EncodeChituImageRGB15Rle`).

use crate::print::bytes::Table;
use crate::raster::{LayerRuns, Run};

/// The longest run of a layer the code can state.
const LONGEST_RUN: u32 = 0x0FFF_FFFF;

/// The grey nearest to `grey` that reading a layer can give for a lit pixel: an odd one, from 3.
pub(in crate::print) fn nearest_grey(grey: u8) -> u8 {
    (grey | 1).max(3)
}

/// Compresses a layer. A grey keeps its upper seven bits, and a lit one gets at least the lowest
/// lit code, so that grey 1 is not written as dark.
pub(in crate::print) fn encode(layer: &LayerRuns) -> Vec<u8> {
    let mut data = Vec::new();
    let mut open: Option<(u8, u32)> = None;
    for run in layer.runs() {
        let grey7 = (run.grey >> 1).max(u8::from(run.grey > 0));
        match &mut open {
            Some((grey, length)) if *grey == grey7 => *length += run.length,
            _ => {
                if let Some((grey, length)) = open.replace((grey7, run.length)) {
                    push_run(&mut data, grey, length);
                }
            }
        }
    }
    if let Some((grey, length)) = open {
        push_run(&mut data, grey, length);
    }
    data
}

/// One pixel is its grey alone. A longer run sets the high bit of the grey and states its length
/// in one to four bytes, big-endian, whose first byte's leading ones count the bytes that follow.
fn push_run(data: &mut Vec<u8>, grey: u8, length: u32) {
    let mut left = length;
    while left > 0 {
        let take = left.min(LONGEST_RUN);
        let [first, second, third, fourth] = take.to_be_bytes();
        match take {
            1 => data.push(grey),
            2..=0x7F => data.extend([grey | 0x80, fourth]),
            0x80..=0x3FFF => data.extend([grey | 0x80, third | 0x80, fourth]),
            0x4000..=0x001F_FFFF => data.extend([grey | 0x80, second | 0xC0, third, fourth]),
            _ => data.extend([grey | 0x80, first | 0xE0, second, third, fourth]),
        }
        left -= take;
    }
}

/// Expands the runs of a layer of `pixels` pixels. `None` when a run is cut short or a lit one
/// reaches past the screen.
pub(in crate::print) fn decode(data: &[u8], pixels: u32) -> Option<Vec<Run>> {
    let mut runs = Vec::new();
    let mut at = 0u64;
    let mut bytes = data.iter().copied();
    while let Some(head) = bytes.next() {
        let grey7 = head & 0x7F;
        let mut length = 1;
        if head & 0x80 != 0 {
            let first = bytes.next()?;
            let more = first.leading_ones();
            if more > 3 {
                return None;
            }
            length = u32::from(first & (0x7F >> more));
            for _ in 0..more {
                length = length << 8 | u32::from(bytes.next()?);
            }
        }
        at += u64::from(length);
        if grey7 != 0 && at > u64::from(pixels) {
            return None;
        }
        let grey = if grey7 == 0 { 0 } else { grey7 << 1 | 1 };
        runs.push(Run { length, grey });
    }
    Some(runs)
}

/// Scrambles the code of layer `index`, counted from 0, or takes the scrambling off again: each
/// word of four bytes is added to without carry, from a stream that the file's `key` and the
/// layer start. A key of 0 stands for a file whose layers are not scrambled.
pub(in crate::print) fn scramble(data: &mut [u8], key: u32, index: u32) {
    if key == 0 {
        return;
    }
    let step = key.wrapping_mul(0x2D83_CDAC).wrapping_add(0xD8A8_3423);
    let mut stream = index
        .wrapping_mul(0x1E15_30CD)
        .wrapping_add(0xEC3D_47CD)
        .wrapping_mul(step);
    for word in data.chunks_mut(4) {
        for (byte, mask) in word.iter_mut().zip(stream.to_le_bytes()) {
            *byte ^= mask;
        }
        stream = stream.wrapping_add(step);
    }
}

/// The bit of a picture's colour that says that a count of repeats follows.
const REPEATS: u16 = 0x20;

/// The longest run of a picture.
const LONGEST_PICTURE_RUN: u16 = 0x0FFF;

/// Bytes of the record ahead of a picture's data.
const PICTURE_HEAD_BYTES: u32 = 32;

/// A picture of `size` as it stands at `at` in a file: where its data is and how long, four words
/// of no use, then the data.
pub(in crate::print) fn picture_record(size: [u32; 2], rgba: &[u8], at: u32) -> Vec<u8> {
    let data = picture(rgba);
    let mut record = Table::default();
    for word in [size[0], size[1], at + PICTURE_HEAD_BYTES, data.len() as u32] {
        record.u32(word);
    }
    record.zeros(4 * 4);
    record.0.extend_from_slice(&data);
    record.0
}

/// Compresses a picture into 16-bit words of five bits each of red, green and blue. A run of one
/// or two dots is written out; a longer one is the colour and the number of its further dots.
fn picture(rgba: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut open: Option<(u16, u16)> = None;
    for &[red, green, blue, _] in rgba.as_chunks::<4>().0 {
        let [red, green, blue] = [red, green, blue].map(|part| u16::from(part >> 3));
        let colour = red << 11 | green << 6 | blue;
        match &mut open {
            Some((held, length)) if *held == colour && *length < LONGEST_PICTURE_RUN => {
                *length += 1;
            }
            _ => {
                if let Some((held, length)) = open.replace((colour, 1)) {
                    push_dots(&mut data, held, length);
                }
            }
        }
    }
    if let Some((colour, length)) = open {
        push_dots(&mut data, colour, length);
    }
    data
}

fn push_dots(data: &mut Vec<u8>, colour: u16, length: u16) {
    let words = match length {
        1 => [Some(colour), None],
        2 => [Some(colour), Some(colour)],
        _ => [Some(colour | REPEATS), Some((length - 1) | 0x3000)],
    };
    for word in words.into_iter().flatten() {
        data.extend(word.to_le_bytes());
    }
}
