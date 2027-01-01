// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The `.cxdlp` form, version 3, of Creality's printers: a header, three pictures, the settings
//! in whole numbers, the area of each layer, the layers as upright runs of pixels, then a mark and
//! a checksum. Numbers have the high byte first, except those of the block of version 3.
//! Translated from UVtools (AGPL-3.0), `CrealityCXDLPFile.cs`.

mod code;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::bytes::{Summed, ending_of, light_byte, light_power, rgb565, u16s, u32s};
use super::form::{Form, Holds, Job, Moving, Resting, WriteSeek};
use super::scene::micron;
use super::{Exposures, FileKind, Format, Moves, PrintError, PrintSettings, TimesWay, Travel};
use crate::checks::{cure, outlines};
use crate::raster::{Edges, LayerRuns, Run, Screen};

/// The sizes of the three preview pictures.
const PICTURE_SIZES: [[u32; 2]; 3] = [[116, 116], [290, 290], [290, 290]];

/// What the file opens with, and what ends it ahead of the checksum: the length of the mark, then
/// the mark.
pub(super) const MAGIC: &[u8; 13] = b"\0\0\0\x09CXSW3DV2\0";

/// How every file of this family opens, whatever its version.
pub(super) const FAMILY: &[u8; 8] = b"\0\0\0\x09CXSW";

const VERSION: u16 = 3;

/// What follows each picture, the table of areas, the block of version 3 and each layer.
const DELIMITER: [u8; 2] = [0x0D, 0x0A];

/// Bytes of the header that are kept free.
const RESERVED_BYTES: usize = 64;

/// The writer of the form.
pub(super) struct Cxdlp;

impl Form for Cxdlp {
    fn holds(&self) -> Holds {
        Holds {
            moving: Moving::BottomLift,
            second_stage: false,
            resting: Resting::OneBeforeExposure,
            fades_from_first: false,
            least_grey: 1,
            transitions: false,
            whole_numbers: true,
            light_power: true,
        }
    }

    fn picture_sizes(&self) -> &'static [[u32; 2]] {
        &PICTURE_SIZES
    }

    fn most_bytes(&self) -> Option<u64> {
        None
    }

    fn ways(&self) -> &'static [TimesWay] {
        &[TimesWay::One, TimesWay::Grey]
    }

    /// The layer's entry, with the area of its largest piece, in pixels, where the file has it.
    fn code(&self, runs: &LayerRuns) -> Vec<u8> {
        code::encode(runs)
    }

    fn write(
        &self,
        out: &mut dyn WriteSeek,
        job: &Job<'_>,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> io::Result<bool> {
        let areas = areas(job)?;

        let mut out = Summed { out, sum: 0 };
        out.write_all(&header(job))?;
        let mut table = Vec::with_capacity(areas.len() * 4);
        u32s(&mut table, &areas);
        out.write_all(&table)?;
        out.write_all(&DELIMITER)?;
        out.write_all(&version_block(job.settings))?;
        let count = areas.len() as f32;
        for ((row, code), area) in job.layers.rows.iter().zip(job.layers.codes()?).zip(&areas) {
            if !step(row.layer as f32 / count) {
                return Ok(false);
            }
            let code = code?;
            out.write_all(&area.to_be_bytes())?;
            out.write_all(&code[4..])?;
        }
        out.write_all(MAGIC)?;
        let sum = out.sum;
        out.write_all(&sum.to_be_bytes())?;
        Ok(true)
    }
}

/// The area of each picture's largest piece, square millimetres times 1000. Each picture's code
/// starts with that area in pixels, four bytes, the high one first.
pub(super) fn areas(job: &Job<'_>) -> io::Result<Vec<u32>> {
    let screen = &job.settings.screen;
    let pixel_mm2 = (screen.size_mm[0] / f64::from(screen.pixels[0]))
        * (screen.size_mm[1] / f64::from(screen.pixels[1]));
    job.layers
        .codes()?
        .map(|code| {
            let code = code?;
            let pixels = u32::from_be_bytes([code[0], code[1], code[2], code[3]]);
            Ok((f64::from(pixels) * pixel_mm2 * 1000.0) as u32)
        })
        .collect()
}

/// The pixels inside the outer outline of the largest piece of `runs`, its hollows among them.
pub(super) fn largest_piece(runs: &LayerRuns) -> u32 {
    let pixels = [runs.width(), runs.height()];
    let (mut largest, mut inside) = (0.0_f64, 0.0);
    // With pixels of 1 mm an area is a number of pixels. Each piece's outline is followed by
    // those of its hollows.
    for outline in outlines(&cure(runs, pixels, [1.0, 1.0])) {
        inside = if outline.hollow {
            inside + outline.area_mm2
        } else {
            outline.area_mm2
        };
        largest = largest.max(inside);
    }
    largest as u32
}

/// The header, the pictures and the settings, up to the table of areas.
fn header(job: &Job<'_>) -> Vec<u8> {
    let settings = job.settings;
    let screen = &settings.screen;
    let mut out = MAGIC.to_vec();
    u16s(&mut out, &[VERSION]);
    string(&mut out, &settings.machine);
    u16s(
        &mut out,
        &[
            job.layers.facts.len() as u16,
            screen.pixels[0] as u16,
            screen.pixels[1] as u16,
        ],
    );
    out.resize(out.len() + RESERVED_BYTES, 0);
    for picture in job.pictures {
        rgb565(&mut out, picture);
        out.extend_from_slice(&DELIMITER);
    }
    let hundredth = |mm: f64| (mm * 100.0).round() / 100.0;
    for mm in [
        hundredth(screen.size_mm[0]),
        hundredth(screen.size_mm[1]),
        micron(settings.layer_mm),
    ] {
        let text: Vec<u16> = mm.to_string().encode_utf16().collect();
        u32s(&mut out, &[text.len() as u32 * 2]);
        u16s(&mut out, &text);
    }
    let (bottom, normal) = (&settings.bottom, &settings.normal);
    // The settings are whole numbers already, as the form holds them.
    let whole = |value: f64| value.round() as u16;
    u16s(
        &mut out,
        &[
            whole(settings.exposure_s * 10.0),
            whole(normal.rest_before_exposure_s),
            whole(settings.bottom_exposure_s),
            settings.bottom_layers as u16,
            whole(bottom.lift[0].height_mm),
            whole(bottom.lift[0].speed_mm_s),
            whole(normal.lift[0].height_mm),
            whole(normal.lift[0].speed_mm_s),
            whole(normal.down_speed_mm_s[0]),
            light_byte(settings.bottom_light_power),
            light_byte(settings.light_power),
        ],
    );
    out
}

/// The block that version 3 adds: the program, the resin and how the slicer changed the picture.
fn version_block(settings: &PrintSettings) -> Vec<u8> {
    let mut out = Vec::new();
    string(
        &mut out,
        concat!("Vulcan Slicer ", env!("CARGO_PKG_VERSION")),
    );
    string(&mut out, &settings.resin);
    // No correction of distortion, with its thickness and focal length.
    out.push(0);
    out.extend_from_slice(&600_u32.to_le_bytes());
    out.extend_from_slice(&300_000_u32.to_le_bytes());
    // A correction of the outline by 0, and none of the depth with its level.
    out.push(1);
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.push(0);
    out.extend_from_slice(&1000_u16.to_le_bytes());
    // Smooth edges in greys from 1 to 255, and no blur with its level.
    out.extend_from_slice(&[1, 1, 255, 0, 2]);
    out.extend_from_slice(&DELIMITER);
    out
}

/// A text behind its length, ending in a zero that the length counts.
pub(super) fn string(out: &mut Vec<u8>, text: &str) {
    u32s(out, &[text.len() as u32 + 1]);
    out.extend_from_slice(text.as_bytes());
    out.push(0);
}

/// A `.cxdlp` file whose layers are read as they are asked for.
pub(super) struct CxdlpFile {
    file: BufReader<File>,
    pixels: [u32; 2],
    /// Where each layer's runs start, bytes from the file's start, and how many there are.
    codes: Vec<(u64, u32)>,
}

impl CxdlpFile {
    /// The runs of layer `number`, counted from 0. `None` when there is no such layer, or its code
    /// cannot be read or is damaged.
    pub fn layer(&mut self, number: u32) -> Option<Vec<Run>> {
        let &(start, lines) = self.codes.get(number as usize)?;
        let mut data = vec![0; lines as usize * code::LINE_BYTES];
        self.file.seek(SeekFrom::Start(start)).ok()?;
        self.file.read_exact(&mut data).ok()?;
        code::decode(&data, self.pixels)
    }
}

/// Reads the settings, the number of layers and where the layers are from `file`, whose name
/// `name` gives the ending.
pub(super) fn open(
    mut file: BufReader<File>,
    name: &str,
) -> Result<(PrintSettings, u32, CxdlpFile), PrintError> {
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData => PrintError::NotAPrintFile {
            file: name.to_owned(),
        },
        _ => PrintError::io(Path::new(name), &error),
    };
    let mut magic = [0; MAGIC.len()];
    file.read_exact(&mut magic).map_err(failed)?;
    if magic != *MAGIC {
        return Err(failed(damaged()));
    }
    let version = read_u16(&mut file).map_err(failed)?;
    if version != VERSION {
        return Err(PrintError::OtherVersion {
            file: name.to_owned(),
            version,
        });
    }
    let (settings, codes) = read_rest(&mut file, name).map_err(failed)?;
    let layers = codes.len() as u32;
    let pixels = settings.screen.pixels;
    Ok((
        settings,
        layers,
        CxdlpFile {
            file,
            pixels,
            codes,
        },
    ))
}

/// The settings and where the layers are, from behind the version to the file's closing mark.
fn read_rest(
    file: &mut BufReader<File>,
    name: &str,
) -> io::Result<(PrintSettings, Vec<(u64, u32)>)> {
    let at = file.stream_position()?;
    let file_bytes = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(at))?;

    let machine = read_string(file)?;
    let layers = read_u16(file)?;
    let pixels = [u32::from(read_u16(file)?), u32::from(read_u16(file)?)];
    if pixels.contains(&0) {
        return Err(damaged());
    }
    let pictures: usize = PICTURE_SIZES
        .iter()
        .map(|[width, height]| (width * height * 2) as usize + DELIMITER.len())
        .sum();
    file.seek_relative((RESERVED_BYTES + pictures) as i64)?;
    let mut mm = [0.0; 3];
    for value in &mut mm {
        let length = read_u32(file)?;
        let bytes = read_bytes(file, length)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&unit| u16::from_be_bytes(unit))
            .collect();
        *value = String::from_utf16_lossy(&units)
            .parse::<f64>()
            .map_err(|_| damaged())?;
    }
    let [width_mm, height_mm, layer_mm] = mm;
    let mut numbers = [0.0; 11];
    for number in &mut numbers {
        *number = f64::from(read_u16(file)?);
    }
    let [
        exposure_tenths,
        rest_s,
        bottom_exposure_s,
        bottom_layers,
        bottom_lift_mm,
        bottom_lift_mm_s,
        lift_mm,
        lift_mm_s,
        down_mm_s,
        bottom_power,
        power,
    ] = numbers;
    // The table of areas and its delimiter, the program's name, then the resin's.
    file.seek_relative(i64::from(layers) * 4 + DELIMITER.len() as i64)?;
    read_string(file)?;
    let resin = read_string(file)?;
    // The numbers of the block and its delimiter.
    file.seek_relative(20 + DELIMITER.len() as i64)?;

    // Each entry is read before the next is counted on, so a count that the file does not hold
    // ends at its end.
    let mut codes = Vec::new();
    for _ in 0..layers {
        read_u32(file)?;
        let lines = read_u32(file)?;
        let start = file.stream_position()?;
        let length = u64::from(lines) * code::LINE_BYTES as u64 + DELIMITER.len() as u64;
        if start + length > file_bytes {
            return Err(damaged());
        }
        codes.push((start, lines));
        file.seek_relative(length as i64)?;
    }
    let mut footer = [0; MAGIC.len()];
    file.read_exact(&mut footer)?;
    if footer != *MAGIC {
        return Err(damaged());
    }

    let moves = |height_mm, speed_mm_s| {
        let travel = |height_mm, speed_mm_s| Travel {
            height_mm,
            speed_mm_s,
        };
        Moves {
            lift: [travel(height_mm, speed_mm_s), travel(0.0, 0.0)],
            down_speed_mm_s: [down_mm_s, 0.0],
            rest_before_exposure_s: rest_s,
            rest_before_lift_s: 0.0,
            rest_after_lift_s: 0.0,
        }
    };
    let settings = PrintSettings {
        machine,
        screen: Screen {
            pixels,
            size_mm: [width_mm, height_mm],
            mirrored: false,
        },
        build_height_mm: 0.0,
        layer_mm,
        exposure_s: exposure_tenths / 10.0,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s,
        light_power: light_power(power),
        bottom_light_power: light_power(bottom_power),
        bottom_layers: bottom_layers as u32,
        transition_layers: 0,
        bottom: moves(bottom_lift_mm, bottom_lift_mm_s),
        normal: moves(lift_mm, lift_mm_s),
        edges: Edges {
            smooth: true,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin,
        resin_maker: String::new(),
        resin_type: String::new(),
        film: String::new(),
        density_g_ml: 0.0,
        vat_celsius: 0.0,
        file: FileKind {
            format: Format::Cxdlp,
            ending: ending_of(name),
        },
    };
    Ok((settings, codes))
}

pub(super) fn damaged() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

pub(super) fn read_u16(file: &mut impl Read) -> io::Result<u16> {
    let mut bytes = [0; 2];
    file.read_exact(&mut bytes)?;
    Ok(u16::from_be_bytes(bytes))
}

fn read_u32(file: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    file.read_exact(&mut bytes)?;
    Ok(u32::from_be_bytes(bytes))
}

/// The next `length` bytes; an error where the file holds fewer.
fn read_bytes(file: &mut impl Read, length: u32) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(u64::from(length)).read_to_end(&mut bytes)?;
    if bytes.len() < length as usize {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

/// A text as [`string`] writes it.
pub(super) fn read_string(file: &mut impl Read) -> io::Result<String> {
    let length = read_u32(file)?;
    let bytes = read_bytes(file, length)?;
    let text = bytes.split(|&byte| byte == 0).next().unwrap_or_default();
    Ok(String::from_utf8_lossy(text).into_owned())
}
