// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The print file's two binary entries: `scene.slice`, the extent of the model and of each
//! layer, and `calc_layer_volumes.data`, the area each layer cures. All little-endian.

use super::{LayerFacts, PrintSettings};

/// What a firmware checks the archive is.
const SCENE_MARK: &str = "ANYCUBIC-PWSZ";

/// Bytes of the scene entry's reserved words, between the model's extent and the rows.
const SCENE_RESERVED_BYTES: usize = 64 * 4;

/// What the volumes entry opens with.
const VOLUMES_MARK: u32 = 0x2025_1024;

/// A thickness the volumes entry states behind its mark, millimetres; a constant in every file.
const VOLUMES_STEP_MM: f32 = 0.2;

/// A height to the micron the machines step in, millimetres.
pub(super) fn micron(mm: f64) -> f64 {
    (mm * 1000.0).round() / 1000.0
}

/// The top of layer `index`, millimetres above the plate.
fn top_mm(settings: &PrintSettings, index: usize) -> f32 {
    micron((index + 1) as f64 * settings.layer_mm) as f32
}

/// The scene entry: the model's extent, then a row per layer between two marks. Every
/// extent is zero and a layer is one piece as large as itself, as the format has it.
pub(super) fn scene_slice(settings: &PrintSettings, layers: &[LayerFacts]) -> Vec<u8> {
    let mut out = Vec::new();
    text(&mut out, SCENE_MARK, 16);
    let program = concat!("Vulcan Slicer ", env!("CARGO_PKG_VERSION"));
    text(&mut out, program, 64);
    // Binary type, version, slice type and model unit.
    for word in [3, 1, 0, 0] {
        u32_le(&mut out, word);
    }
    f32_le(&mut out, 1.0);
    u32_le(&mut out, layers.len() as u32);
    zeros(&mut out, 7 * 4);
    zeros(&mut out, SCENE_RESERVED_BYTES);
    out.extend_from_slice(b"<---");
    u32_le(&mut out, layers.len() as u32);
    for (index, layer) in layers.iter().enumerate() {
        f32_le(&mut out, top_mm(settings, index));
        f32_le(&mut out, layer.area_mm2 as f32);
        zeros(&mut out, 4 * 4);
        u32_le(&mut out, 1);
        f32_le(&mut out, layer.area_mm2 as f32);
        zeros(&mut out, 8 * 4);
    }
    out.extend_from_slice(b"--->");
    out
}

/// The volumes entry: a row per layer stating its top, the layer height and the area it cures.
pub(super) fn layer_volumes(settings: &PrintSettings, layers: &[LayerFacts]) -> Vec<u8> {
    let mut out = Vec::new();
    u32_le(&mut out, VOLUMES_MARK);
    f32_le(&mut out, VOLUMES_STEP_MM);
    u32_le(&mut out, 1);
    u32_le(&mut out, layers.len() as u32);
    for (index, layer) in layers.iter().enumerate() {
        u32_le(&mut out, index as u32 + 1);
        f32_le(&mut out, top_mm(settings, index));
        f32_le(&mut out, micron(settings.layer_mm) as f32);
        zeros(&mut out, 8 * 4);
        f32_le(&mut out, layer.area_mm2 as f32);
    }
    out
}

/// `value` in a field of `width` bytes, padded with zeros and always ending in one.
fn text(out: &mut Vec<u8>, value: &str, width: usize) {
    let kept = value.len().min(width - 1);
    out.extend_from_slice(&value.as_bytes()[..kept]);
    zeros(out, width - kept);
}

fn u32_le(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn f32_le(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn zeros(out: &mut Vec<u8>, count: usize) {
    out.resize(out.len() + count, 0);
}
