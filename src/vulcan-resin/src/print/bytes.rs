// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
// Copyright (c) 2020-2026 PTRTECH
// Translated from UVtools (AGPL-3.0-only)
//! What the readers and writers of the print files share: words and numbers, fields of text,
//! tables of little-endian numbers, and what a file's name, weight and volume tell.

use std::io::{self, Write};
use std::path::Path;

use super::Picture;
use super::form::WriteSeek;

/// The checksum of Creality's print files, carried on from `sum`, which is 0 at the start of a
/// file, over `bytes`: a CRC-32 that starts at 0 and is not inverted at the end.
pub(super) fn checksum(sum: u32, bytes: &[u8]) -> u32 {
    let mut crc = crc32fast::Hasher::new_with_initial(!sum);
    crc.update(bytes);
    !crc.finalize()
}

/// A file that keeps the [`checksum`] of what has gone into it.
pub(super) struct Summed<'a> {
    pub(super) out: &'a mut dyn WriteSeek,
    pub(super) sum: u32,
}

impl Write for Summed<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.out.write(bytes)?;
        self.sum = checksum(self.sum, &bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// A picture in 16 bits a dot, five of red, six of green and five of blue, laid over black.
pub(super) fn rgb565(out: &mut Vec<u8>, picture: &Picture) {
    for dot in picture.rgba.as_chunks::<4>().0 {
        let [red, green, blue] =
            [0, 1, 2].map(|colour| u16::from(dot[colour]) * u16::from(dot[3]) / 255);
        u16s(out, &[(red >> 3) << 11 | (green >> 2) << 5 | blue >> 3]);
    }
}

/// A light power of 0 to 1 as the files hold it, 0 to 255.
pub(super) fn light_byte(power: f64) -> u16 {
    (power * 255.0).round() as u16
}

/// The light power of 0 to 1 that a file states as `byte`, to the nearest hundredth and at least
/// one hundredth, the least a resin holds.
pub(super) fn light_power(byte: f64) -> f64 {
    (byte / 255.0 * 100.0).round().max(1.0) / 100.0
}

/// `values` with the high byte first.
pub(super) fn u16s(out: &mut Vec<u8>, values: &[u16]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

/// `values` with the high byte first.
pub(super) fn u32s(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

/// The little-endian 32-bit word number `index` of `bytes`.
pub(super) fn word(bytes: &[u8], index: usize) -> u32 {
    let at = index * 4;
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The 32-bit number at word `index` of `bytes`, as [`shortest`] gives it.
pub(super) fn number(bytes: &[u8], index: usize) -> f64 {
    shortest(f32::from_bits(word(bytes, index)))
}

/// `narrow` as the shortest decimal that gives the same 32-bit number: the value that was
/// written, without the noise of widening it.
pub(super) fn shortest(narrow: f32) -> f64 {
    narrow.to_string().parse().unwrap_or(f64::from(narrow))
}

/// The text of a field, up to its first zero.
pub(super) fn field_text(field: &[u8]) -> String {
    let text = field.split(|&byte| byte == 0).next().unwrap_or_default();
    String::from_utf8_lossy(text).into_owned()
}

/// `value` in a field of `width` bytes, cut at a letter's edge, padded with zeros and always
/// ending in one.
pub(super) fn text_field(out: &mut Vec<u8>, value: &str, width: usize) {
    let kept = value.floor_char_boundary(width - 1);
    out.extend_from_slice(&value.as_bytes()[..kept]);
    out.resize(out.len() + width - kept, 0);
}

/// The ending of the file called `name`, lower case, without the point.
pub(super) fn ending_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|ending| ending.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// The weight of one millilitre, grams, to the hundredth, of resin of which `millilitres` weigh
/// `grams`; 0 when a file states neither.
pub(super) fn density(grams: f64, millilitres: f64) -> f64 {
    if grams > 0.0 && millilitres > 0.0 {
        (grams / millilitres * 100.0).round() / 100.0
    } else {
        0.0
    }
}

/// A table of little-endian numbers being built.
#[derive(Default)]
pub(super) struct Table(pub(super) Vec<u8>);

impl Table {
    pub(super) fn u16(&mut self, value: u16) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub(super) fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    /// `value` as a 32-bit number.
    pub(super) fn f32(&mut self, value: f64) {
        self.0.extend_from_slice(&(value as f32).to_le_bytes());
    }

    pub(super) fn zeros(&mut self, bytes: usize) {
        self.0.resize(self.0.len() + bytes, 0);
    }

    /// A field of text, as [`text_field`] writes it.
    pub(super) fn text(&mut self, value: &str, width: usize) {
        text_field(&mut self.0, value, width);
    }
}
