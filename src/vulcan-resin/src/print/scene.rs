// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The print file's two binary entries: `scene.slice`, the extent of the model and of each
//! layer, and `calc_layer_volumes.data`, the area each layer cures. All little-endian.

use super::bytes::Table;
use super::{LayerFacts, PrintSettings};

/// What a firmware checks the archive is.
const SCENE_MARK: &str = "ANYCUBIC-PWSZ";

/// Bytes of the scene entry's reserved words, between the model's extent and the rows.
const SCENE_RESERVED_BYTES: usize = 64 * 4;

/// What the volumes entry opens with.
const VOLUMES_MARK: u32 = 0x2025_1024;

/// A thickness the volumes entry states behind its mark, millimetres; a constant in every file.
const VOLUMES_STEP_MM: f64 = 0.2;

/// A height to the micron the machines step in, millimetres.
pub(super) fn micron(mm: f64) -> f64 {
    (mm * 1000.0).round() / 1000.0
}

/// The top of layer `index`, millimetres above the plate.
fn top_mm(settings: &PrintSettings, index: usize) -> f64 {
    micron((index + 1) as f64 * settings.layer_mm)
}

/// The scene entry: the model's extent, then a row per layer between two marks. Every
/// extent is zero and a layer is one piece as large as itself, as the format has it.
pub(super) fn scene_slice(settings: &PrintSettings, layers: &[LayerFacts]) -> Vec<u8> {
    let mut out = Table::default();
    out.text(SCENE_MARK, 16);
    let program = concat!("Vulcan Slicer ", env!("CARGO_PKG_VERSION"));
    out.text(program, 64);
    // Binary type, version, slice type and model unit.
    for word in [3, 1, 0, 0] {
        out.u32(word);
    }
    out.f32(1.0);
    out.u32(layers.len() as u32);
    out.zeros(7 * 4);
    out.zeros(SCENE_RESERVED_BYTES);
    out.0.extend_from_slice(b"<---");
    out.u32(layers.len() as u32);
    for (index, layer) in layers.iter().enumerate() {
        out.f32(top_mm(settings, index));
        out.f32(layer.area_mm2);
        out.zeros(4 * 4);
        out.u32(1);
        out.f32(layer.area_mm2);
        out.zeros(8 * 4);
    }
    out.0.extend_from_slice(b"--->");
    out.0
}

/// The volumes entry: a row per layer stating its top, the layer height and the area it cures.
pub(super) fn layer_volumes(settings: &PrintSettings, layers: &[LayerFacts]) -> Vec<u8> {
    let mut out = Table::default();
    out.u32(VOLUMES_MARK);
    out.f32(VOLUMES_STEP_MM);
    out.u32(1);
    out.u32(layers.len() as u32);
    for (index, layer) in layers.iter().enumerate() {
        out.u32(index as u32 + 1);
        out.f32(top_mm(settings, index));
        out.f32(micron(settings.layer_mm));
        out.zeros(8 * 4);
        out.f32(layer.area_mm2);
    }
    out.0
}
