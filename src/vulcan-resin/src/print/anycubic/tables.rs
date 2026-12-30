// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
// Translated from UVtools (AGPL-3.0-only)
//! The tables of an older Anycubic file, as `AnycubicFile` of UVtools lays them out. All
//! numbers are little-endian. A table with a name opens with it, in twelve bytes, and a length.

use super::super::bytes::Table;

/// What a file opens with, and the version that follows.
pub(super) const MAGIC: &[u8; 8] = b"ANYCUBIC";

/// Bytes of a table's name and of the mark.
const NAME_BYTES: usize = 12;

/// Bytes of a named table's name and length.
pub(super) const NAMED_BYTES: u32 = 16;

/// Bytes of one row of the layer table and of the table of 518.
pub(super) const LAYER_ROW_BYTES: u32 = 32;
const SUB_ROW_BYTES: u32 = 44;

/// Bytes of the program's table, which has no name.
const SOFTWARE_BYTES: u32 = 164;

/// The values of the extra table behind its name and length.
pub(super) const EXTRA_VALUES: usize = 14;

/// Where the tables of a file lie; 0 for one that is not there.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Addresses {
    pub(super) header: u32,
    pub(super) software: u32,
    pub(super) preview: u32,
    pub(super) colors: u32,
    pub(super) layer_table: u32,
    pub(super) extra: u32,
    pub(super) machine: u32,
    pub(super) layer_data: u32,
    pub(super) model: u32,
    pub(super) sub_layers: u32,
    pub(super) preview2: u32,
}

/// Bytes of the mark at the start of a file of `version`.
pub(super) fn mark_bytes(version: u32) -> u32 {
    match version {
        518.. => 64,
        517 => 56,
        516 => 52,
        _ => 48,
    }
}

/// Bytes of the header behind its name and length.
pub(super) fn header_length(version: u32) -> u32 {
    match version {
        518.. => 96,
        517 => 92,
        516 => 84,
        _ => 80,
    }
}

/// A table that opens with its `name` and `length`.
pub(super) fn named(name: &str, length: u32) -> Table {
    let mut table = Table::default();
    table.text(name, NAME_BYTES);
    table.u32(length);
    table
}

/// The mark: what the file is and where its tables lie.
pub(super) fn file_mark(version: u32, at: &Addresses) -> Vec<u8> {
    let tables = match version {
        518.. => 11,
        517 => 9,
        516 => 8,
        515 => 5,
        _ => 4,
    };
    let mut mark = Table::default();
    mark.text("ANYCUBIC", NAME_BYTES);
    for value in [
        version,
        tables,
        at.header,
        at.software,
        at.preview,
        at.colors,
        at.layer_table,
        at.extra,
    ] {
        mark.u32(value);
    }
    if version >= 516 {
        mark.u32(at.machine);
    }
    mark.u32(at.layer_data);
    if version >= 517 {
        mark.u32(at.model);
    }
    if version >= 518 {
        mark.u32(at.sub_layers);
        mark.u32(at.preview2);
    }
    mark.0
}

/// A picture of the plate in 16-bit colours, five bits of red, six of green and five of blue.
fn colours_565(rgba: &[u8]) -> impl Iterator<Item = u16> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|&[red, green, blue, _]| {
            let [red, green, blue] = [red, green, blue].map(u16::from);
            (red & 0xF8) << 8 | (green & 0xFC) << 3 | blue >> 3
        })
}

/// The first picture.
pub(super) fn preview(size: [u32; 2], rgba: &[u8]) -> Vec<u8> {
    // The length of a picture table counts its name and length too.
    let mut table = named("PREVIEW", 28 + size[0] * size[1] * 2);
    table.u32(size[0]);
    table.text("x", 4);
    table.u32(size[1]);
    colours_565(rgba).for_each(|colour| table.u16(colour));
    table.0
}

/// The second picture, of version 518.
pub(super) fn preview2(size: [u32; 2], rgba: &[u8]) -> Vec<u8> {
    let mut table = named("PREVIEW2", 28 + size[0] * size[1] * 2);
    table.u32(size[0]);
    table.u16(4293);
    table.u16(0);
    table.u32(size[1]);
    colours_565(rgba).for_each(|colour| table.u16(colour));
    table.0
}

/// Which grey each step of a layer stands for, with `anti_aliasing` steps.
pub(super) fn colour_table(anti_aliasing: u32) -> Vec<u8> {
    let mut table = Table::default();
    table.u32(0);
    table.u32(16);
    let step = 255.0 / f64::from(anti_aliasing);
    table
        .0
        .extend((1..=16).map(|i| (f64::from(i) * step).min(255.0) as u8));
    table.u32(0);
    table.0
}

/// The machine, from version 516.
pub(super) struct Machine<'a> {
    pub(super) name: &'a str,
    pub(super) on_off: bool,
    pub(super) size_mm: [f64; 2],
    pub(super) height_mm: f64,
    pub(super) pixels: [u32; 2],
    pub(super) newest_version: u32,
}

pub(super) fn machine(version: u32, machine: &Machine<'_>) -> Vec<u8> {
    // The length counts the name and length too.
    let length = if version >= 518 { 224 } else { 156 };
    let mut table = named("MACHINE", length);
    table.text(machine.name, 96);
    table.text(if machine.on_off { "pwsImg" } else { "pw0Img" }, 16);
    table.u32(16);
    table.u32(match version {
        518.. => 15,
        517 => 7,
        _ => 1,
    });
    table.f32(machine.size_mm[0]);
    table.f32(machine.size_mm[1]);
    table.f32(machine.height_mm);
    table.u32(machine.newest_version);
    table.u32(6_506_241);
    if version >= 518 {
        for side in 0..2 {
            table.f32(machine.size_mm[side] / f64::from(machine.pixels[side]) * 1000.0);
        }
        // Eight padding words, the number of displays and one more padding word.
        for word in [0, 0, 0, 0, 0, 0, 0, 0, 1, 0] {
            table.u32(word);
        }
        table.u16(machine.pixels[0] as u16);
        table.u16(machine.pixels[1] as u16);
        for _ in 0..4 {
            table.u32(0);
        }
    }
    table.0
}

/// Which program wrote the file, from version 517. The table has no name.
pub(super) fn software() -> Vec<u8> {
    let mut table = Table::default();
    table.text("Vulcan Slicer", 32);
    table.u32(SOFTWARE_BYTES);
    table.text(env!("CARGO_PKG_VERSION"), 32);
    table.text(std::env::consts::OS, 64);
    table.text("3.3-CoreProfile", 32);
    table.0
}

/// The extent of the model, from version 517. Only its height is stated: the layers are coded
/// before the file is written, and what is kept of them does not say where they are lit.
pub(super) fn model(height_mm: f64) -> Vec<u8> {
    // The length counts the name and length too.
    let mut table = named("MODEL", 48);
    for value in [0.0, 0.0, 0.0, 0.0, 0.0, height_mm] {
        table.f32(value);
    }
    // No word on supports.
    table.u32(0);
    table.f32(0.0);
    table.0
}

/// Bytes of the whole table of 518 that lists the layers once more.
pub(super) fn sub_layers_bytes(layers: u32) -> u32 {
    24 + SUB_ROW_BYTES * layers
}

/// The table of 518: where each layer lies and how many of its pixels are lit.
pub(super) fn sub_layers(rows: impl ExactSizeIterator<Item = [u32; 3]>) -> Vec<u8> {
    let layers = rows.len() as u32;
    let mut table = named("SUBIMGS", sub_layers_bytes(layers));
    table.u32(layers);
    table.u32(1);
    for row in rows {
        row.into_iter().for_each(|value| table.u32(value));
        for _ in 0..8 {
            table.f32(0.0);
        }
    }
    table.0
}
