// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The images inside a print file: the layers in the PW0 run-length code of the Anycubic
//! containers, and the PNG pictures.

use super::Picture;
use crate::raster::{LayerRuns, Run};

/// The step between two of the sixteen greys a layer image carries, in 8-bit greys.
const GREY_STEP: u8 = 17;

/// Longest run the two-byte form can carry: twelve bits of length.
const MAX_LONG_RUN: u32 = 0x0FFF;

/// Longest run the one-byte form can carry: four bits of length.
const MAX_SHORT_RUN: u32 = 0x000F;

/// The grey nearest to `grey` that PW0 code holds as lit.
pub(super) fn nearest_grey(grey: u8) -> u8 {
    let nearest = grey.saturating_add(GREY_STEP / 2) / GREY_STEP * GREY_STEP;
    nearest.max(GREY_STEP)
}

/// Compresses a layer into PW0 code.
///
/// The code carries four bits of grey. A grey takes the next of the sixteen steps at or above it,
/// as the files that print on this family do, so a lit pixel never turns dark. Neighbouring runs
/// that land on the same step are written as one.
pub(super) fn encode(layer: &LayerRuns) -> Vec<u8> {
    let mut data = Vec::new();
    let mut open: Option<(u8, u32)> = None;
    for run in layer.runs() {
        let grey4 = run.grey.div_ceil(GREY_STEP);
        match &mut open {
            Some((colour, length)) if *colour == grey4 => *length += run.length,
            _ => {
                if let Some((colour, length)) = open.replace((grey4, run.length)) {
                    push_run(&mut data, colour, length);
                }
            }
        }
    }
    if let Some((colour, length)) = open {
        push_run(&mut data, colour, length);
    }
    data
}

/// Black and white take the two-byte form, every grey between them the one-byte form.
///
/// A nibble of 0 or 0xF in the high nibble of a one-byte chunk could not be told from the
/// first byte of a two-byte one, which is why the format spends a whole word on them and
/// gets runs of 4095 back for it.
fn push_run(data: &mut Vec<u8>, colour: u8, length: u32) {
    let long = colour == 0 || colour == 0x0F;
    let limit = if long { MAX_LONG_RUN } else { MAX_SHORT_RUN };

    let mut left = length;
    while left > 0 {
        let take = left.min(limit);
        if long {
            // The word is big-endian, unlike every other field of the container.
            let word = (u16::from(colour) << 12) | take as u16;
            data.extend_from_slice(&word.to_be_bytes());
        } else {
            data.push(colour << 4 | take as u8);
        }
        left -= take;
    }
}

/// Expands PW0 code into runs of 8-bit grey, or `None` when a two-byte run is cut short.
pub(super) fn decode(data: &[u8]) -> Option<Vec<Run>> {
    let mut runs = Vec::new();
    let mut bytes = data.iter();
    while let Some(&head) = bytes.next() {
        let colour = head >> 4;
        let length = if colour == 0 || colour == 0x0F {
            u32::from(u16::from_be_bytes([head, *bytes.next()?])) & MAX_LONG_RUN
        } else {
            u32::from(head) & MAX_SHORT_RUN
        };
        runs.push(Run {
            length,
            grey: colour * GREY_STEP,
        });
    }
    Some(runs)
}

/// A layer as a grey PNG picture whose longer side is `longest_side` dots. A dot takes the
/// brightest pixel under it, so thin walls stay visible.
pub fn layer_png(runs: &LayerRuns, longest_side: u32) -> Vec<u8> {
    let px_per_dot = f64::from(runs.width().max(runs.height())) / f64::from(longest_side);
    let size = [runs.width(), runs.height()]
        .map(|pixels| (f64::from(pixels) / px_per_dot).round().max(1.0) as u32);
    let dots = runs.picture([0.0, 0.0], [px_per_dot; 2], size);
    png_of(size, png::ColorType::Grayscale, &dots)
}

/// A picture of a print file as a PNG with opacity.
pub fn picture_png(picture: &Picture) -> Vec<u8> {
    png_of(picture.size, png::ColorType::Rgba, &picture.rgba)
}

/// A grey PNG of `size` dots, one byte each, row by row from the top.
pub fn grey_png(size: [u32; 2], greys: &[u8]) -> Vec<u8> {
    png_of(size, png::ColorType::Grayscale, greys)
}

/// An 8-bit PNG of `size` dots holding `data` in the layout of `colour`.
pub(super) fn png_of(size: [u32; 2], colour: png::ColorType, data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size[0], size[1]);
    encoder.set_color(colour);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| {
            writer.write_image_data(data)?;
            writer.finish()
        })
        .expect("a picture of a size above zero with all its dots is written to memory");
    bytes
}
