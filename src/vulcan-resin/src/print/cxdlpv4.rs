// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The `.cxdlpv4` form, version 4, of Creality's printers: a header, two pictures, the settings of
//! the whole file, a table with a row for each picture of a layer, then each picture behind its
//! own movement, and a checksum. The opening up to the machine's name has the high byte first,
//! every number behind it the low byte. Speeds in the file are millimetres per minute. A layer is
//! coded in one of two codes, which the file does not name. Translated from UVtools (AGPL-3.0),
//! `CrealityCXDLPv4File.cs`.

mod code;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::bytes::{Summed, Table, density, ending_of, light_byte, light_power, number, word};
use super::ctb::code as chitu;
use super::cxdlp::{MAGIC, areas, damaged, largest_piece, read_string, read_u16, string};
use super::form::{Form, Holds, Job, Moving, Resting, WriteSeek};
use super::reader::Heights;
use super::scene::micron;
use super::{FileKind, Format, Moves, PrintError, PrintSettings, Row, TimesWay, Travel};
use crate::raster::{Edges, LayerRuns, Run, Screen};

/// The version of the form.
pub(super) const VERSION: u16 = 4;

/// The sizes of the two preview pictures, smallest first.
const PICTURE_SIZES: [[u32; 2]; 2] = [[120, 120], [300, 300]];

/// Bytes of the header behind the machine's name.
const HEADER_BYTES: usize = 80;
const PARAMETER_BYTES: usize = 68;
const SLICER_BYTES: usize = 76;
/// A row of the layer table.
const ROW_BYTES: usize = 40;
/// A picture's movement and light power, ahead of its code.
const RECORD_BYTES: usize = 44;

/// The writer of the form.
pub(super) struct CxdlpV4 {
    /// Whether layers are coded in pairs of pixels in 8 greys, as the HALOT-X1 reads them, and
    /// not in the seven bits of the `.ctb` files.
    pub pairs: bool,
}

impl Form for CxdlpV4 {
    fn holds(&self) -> Holds {
        Holds {
            moving: Moving::Full,
            second_stage: true,
            resting: Resting::Each,
            fades_from_first: false,
            least_grey: if self.pairs { code::LEAST_GREY } else { 1 },
            transitions: true,
            whole_numbers: false,
            light_power: true,
        }
    }

    fn picture_sizes(&self) -> &'static [[u32; 2]] {
        &PICTURE_SIZES
    }

    /// The places in the file are 32-bit numbers.
    fn most_bytes(&self) -> Option<u64> {
        Some(u32::MAX.into())
    }

    fn ways(&self) -> &'static [TimesWay] {
        &[TimesWay::One, TimesWay::Again, TimesWay::Grey]
    }

    fn nearest_grey(&self, grey: u8) -> u8 {
        if self.pairs {
            code::nearest_grey(grey)
        } else {
            chitu::nearest_grey(grey)
        }
    }

    /// The lit pixels of the largest piece, where the file has its area, then the layer's code.
    fn code(&self, runs: &LayerRuns) -> Vec<u8> {
        let mut out = largest_piece(runs).to_be_bytes().to_vec();
        out.extend(if self.pairs {
            code::encode(runs)
        } else {
            chitu::encode(runs)
        });
        out
    }

    fn write(
        &self,
        out: &mut dyn WriteSeek,
        job: &Job<'_>,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> io::Result<bool> {
        let (settings, layers) = (job.settings, job.layers);
        let areas = areas(job)?;
        // Each code without the four bytes of its area.
        let mut start = 0;
        let lengths: Vec<u64> = layers
            .rows
            .iter()
            .map(|row| {
                let length = row.end - start - 4;
                start = row.end;
                length
            })
            .collect();

        // Every place is known ahead, so the file is written from front to back, as its
        // checksum asks.
        let mut opening = MAGIC.to_vec();
        opening.extend_from_slice(&VERSION.to_be_bytes());
        string(&mut opening, &settings.machine);
        let mut at = (opening.len() + HEADER_BYTES) as u64;
        let mut pictures = Vec::new();
        let mut picture_at = [0; 2];
        for (start, picture) in picture_at.iter_mut().zip(job.pictures) {
            *start = place(at)?;
            let record = chitu::picture_record(picture.size, &picture.rgba, *start);
            at += record.len() as u64;
            pictures.extend(record);
        }
        let parameters_at = place(at)?;
        let slicer_at = place(at + PARAMETER_BYTES as u64)?;
        let table_at = place(at + (PARAMETER_BYTES + SLICER_BYTES) as u64)?;
        let mut data_at = u64::from(table_at) + (layers.rows.len() * ROW_BYTES) as u64;

        let mut table = Table::default();
        for ((row, &length), &area) in layers.rows.iter().zip(&lengths).zip(&areas) {
            let (lit_s, _) = settings.of_row(*row);
            let bytes = RECORD_BYTES as u64 + length;
            table.f32(micron(f64::from(row.layer + 1) * settings.layer_mm));
            table.f32(lit_s);
            // No pause: the rests are in the record.
            table.f32(0.0);
            table.u32(place(data_at)?);
            table.u32(place(bytes)?);
            // The kind of data and the distance of its middle.
            table.zeros(2 * 4);
            table.u32(area);
            table.zeros(2 * 4);
            data_at += bytes;
        }

        let mut out = Summed { out, sum: 0 };
        out.write_all(&opening)?;
        out.write_all(&header(
            job,
            picture_at,
            [parameters_at, slicer_at, table_at],
        ))?;
        out.write_all(&pictures)?;
        out.write_all(&parameters(job))?;
        out.write_all(&slicer(settings))?;
        out.write_all(&table.0)?;
        let count = layers.facts.len() as f32;
        for (row, code) in layers.rows.iter().zip(layers.codes()?) {
            if !step(row.layer as f32 / count) {
                return Ok(false);
            }
            let code = code?;
            out.write_all(&record(settings, *row))?;
            out.write_all(&code[4..])?;
        }
        let sum = out.sum;
        out.write_all(&sum.to_be_bytes())?;
        Ok(true)
    }
}

/// `at` as the 32-bit number the file states.
fn place(at: u64) -> io::Result<u32> {
    u32::try_from(at).map_err(|_| io::ErrorKind::FileTooLarge.into())
}

/// The header behind the machine's name, with the places of the pictures and of the tables of
/// parameters, of the slicer and of the layers.
fn header(job: &Job<'_>, picture_at: [u32; 2], tables_at: [u32; 3]) -> Vec<u8> {
    let settings = job.settings;
    let screen = &settings.screen;
    let [parameters_at, slicer_at, table_at] = tables_at;
    let layers = job.layers.facts.len() as f64;
    let mut out = Table::default();
    out.u16(screen.pixels[0] as u16);
    out.u16(screen.pixels[1] as u16);
    out.f32(screen.size_mm[0]);
    out.f32(screen.size_mm[1]);
    out.f32(settings.build_height_mm);
    out.f32(micron(layers * settings.layer_mm));
    out.f32(settings.layer_mm);
    out.u32(settings.bottom_layers);
    out.u32(picture_at[0]);
    out.u32(table_at);
    out.u32(job.layers.rows.len() as u32);
    out.u32(picture_at[1]);
    out.u32(job.time_s.round() as u32);
    out.u32(screen.mirrored.into());
    out.u32(parameters_at);
    out.u32(PARAMETER_BYTES as u32);
    // The level of smoothing; the greys are in the layers' code.
    out.u32(1);
    out.u16(light_byte(settings.light_power));
    out.u16(light_byte(settings.bottom_light_power));
    // No key: the layers are not scrambled.
    out.u32(0);
    out.u32(slicer_at);
    out.u32(SLICER_BYTES as u32);
    out.0
}

/// The print parameters. The file has one speed of the way down, that of the normal layers.
fn parameters(job: &Job<'_>) -> Vec<u8> {
    let settings = job.settings;
    let mut table = Table::default();
    for moves in [&settings.bottom, &settings.normal] {
        let [first, second] = moves.lift;
        table.f32(first.height_mm + second.height_mm);
        table.f32(first.speed_mm_s * 60.0);
    }
    table.f32(settings.normal.down_speed_mm_s[0] * 60.0);
    table.f32(job.resin_ml);
    table.f32(job.resin_ml * settings.density_g_ml);
    // The cost is not known, and there are no pauses.
    table.zeros(3 * 4);
    table.u32(settings.bottom_layers);
    table.f32(settings.exposure_s);
    table.f32(settings.bottom_exposure_s);
    table.zeros(4 * 4);
    table.0
}

/// The slicer's table: the second stages, the rests of the normal layers and that each picture's
/// own values count.
fn slicer(settings: &PrintSettings) -> Vec<u8> {
    let (bottom, normal) = (&settings.bottom, &settings.normal);
    let mut table = Table::default();
    for moves in [bottom, normal] {
        table.f32(moves.lift[1].height_mm);
        table.f32(moves.lift[1].speed_mm_s * 60.0);
    }
    let [height_mm, speed_mm_s] = last_way_down(normal);
    table.f32(height_mm);
    table.f32(speed_mm_s * 60.0);
    table.f32(normal.rest_after_lift_s);
    table.u32(1);
    // No date.
    table.u32(0);
    table.u32(1);
    // No version of the program.
    table.u32(0);
    table.f32(normal.rest_before_exposure_s);
    table.f32(normal.rest_before_lift_s);
    table.f32(settings.exposure_s);
    table.f32(settings.bottom_exposure_s);
    table.f32(normal.rest_after_lift_s);
    table.u32(settings.transition_layers);
    table.zeros(2 * 4);
    table.0
}

/// The distance, millimetres, and the speed, millimetres per second, of the way down next to the
/// film. Without a second lift distance there is no such part.
fn last_way_down(moves: &Moves) -> [f64; 2] {
    let [near, far] = moves.lift;
    let height_mm = if far.height_mm > 0.0 {
        near.height_mm
    } else {
        0.0
    };
    [height_mm, moves.down_speed_mm_s[1]]
}

/// The movement and the light power of `row`, ahead of its code.
fn record(settings: &PrintSettings, row: Row) -> Vec<u8> {
    let (_, moves) = settings.of_row(row);
    let [first, second] = moves.lift;
    let [height_mm, speed_mm_s] = last_way_down(&moves);
    let mut out = Table::default();
    out.f32(first.height_mm + second.height_mm);
    out.f32(first.speed_mm_s * 60.0);
    out.f32(second.height_mm);
    out.f32(second.speed_mm_s * 60.0);
    out.f32(moves.down_speed_mm_s[0] * 60.0);
    out.f32(height_mm);
    out.f32(speed_mm_s * 60.0);
    out.f32(moves.rest_before_lift_s);
    out.f32(moves.rest_after_lift_s);
    out.f32(moves.rest_before_exposure_s);
    out.f32(light_byte(settings.light_power_of_layer(row.layer)).into());
    out.0
}

/// A `.cxdlpv4` file whose layers are read as they are asked for.
pub(super) struct CxdlpV4File {
    file: BufReader<File>,
    /// Where each row's code starts, bytes from the file's start, and how long it is.
    codes: Vec<(u64, u32)>,
    /// The layers the rows make.
    pub(super) heights: Heights,
    pixels: [u32; 2],
    pairs: bool,
}

impl CxdlpV4File {
    /// The runs of row `number`, counted from 0. `None` when there is no such row, or its code
    /// cannot be read or is damaged.
    pub fn row(&mut self, number: u32) -> Option<Vec<Run>> {
        let &(start, length) = self.codes.get(number as usize)?;
        let data = bytes_at(&mut self.file, start, length.into()).ok()?;
        if self.pairs {
            code::decode(&data, self.pixels)
        } else {
            chitu::decode(&data, self.pixels[0] * self.pixels[1])
        }
    }
}

/// The `length` bytes at `at`; an error where the file holds fewer.
fn bytes_at(file: &mut BufReader<File>, at: u64, length: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes)?;
    if (bytes.len() as u64) < length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

/// Reads the settings, the number of layers and where the layers are from `file`, whose name
/// `name` gives the ending. Rows at one height are one layer.
pub(super) fn open(
    mut file: BufReader<File>,
    name: &str,
) -> Result<(PrintSettings, u32, CxdlpV4File), PrintError> {
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData => PrintError::NotAPrintFile {
            file: name.to_owned(),
        },
        _ => PrintError::io(Path::new(name), &error),
    };
    // The mark and the version, which told that the file is of this form.
    file.seek(SeekFrom::Start(MAGIC.len() as u64))
        .map_err(failed)?;
    read_u16(&mut file).map_err(failed)?;
    let machine = read_string(&mut file).map_err(failed)?;
    let mut header = [0; HEADER_BYTES];
    file.read_exact(&mut header).map_err(failed)?;
    if word(&header, 17) != 0 {
        return Err(PrintError::Encrypted {
            file: name.to_owned(),
        });
    }
    read_rest(file, &header, machine, name).map_err(failed)
}

/// The settings, the number of layers and where the layers are, as `header` leads to them.
fn read_rest(
    mut file: BufReader<File>,
    header: &[u8],
    machine: String,
    name: &str,
) -> io::Result<(PrintSettings, u32, CxdlpV4File)> {
    let size = word(header, 0);
    let pixels = [size & 0xFFFF, size >> 16];
    let area = pixels[0].checked_mul(pixels[1]).filter(|&area| area > 0);
    if area.is_none() {
        return Err(damaged());
    }
    let parameters = bytes_at(&mut file, word(header, 13).into(), PARAMETER_BYTES as u64)?;
    let slicer = bytes_at(&mut file, word(header, 18).into(), SLICER_BYTES as u64)?;
    let table = bytes_at(
        &mut file,
        word(header, 8).into(),
        u64::from(word(header, 9)) * ROW_BYTES as u64,
    )?;
    let rows = table.as_chunks::<ROW_BYTES>().0;
    let heights = Heights::of(rows.iter().map(|row| (word(row, 0), number(row, 1))));

    let file_bytes = file.seek(SeekFrom::End(0))?;
    let mut codes = Vec::with_capacity(rows.len());
    for row in rows {
        let start = u64::from(word(row, 3)) + RECORD_BYTES as u64;
        let length = word(row, 4)
            .checked_sub(RECORD_BYTES as u32)
            .ok_or_else(damaged)?;
        if start + u64::from(length) > file_bytes {
            return Err(damaged());
        }
        codes.push((start, length));
    }
    // The header does not name the code, so the first layer tells: pairs only when it reads as a
    // whole screen of them.
    let pairs = match codes.first() {
        Some(&(start, length)) => {
            let data = bytes_at(&mut file, start, length.into())?;
            code::decode(&data, pixels).is_some()
        }
        None => false,
    };

    // The settings of the whole file are those of the normal layers. The bottom layers have
    // their own lift there, and the rest of their movement with the first layer.
    let value = |table: &[u8], index| number(table, index);
    let first = match rows.first() {
        Some(row) => Some(bytes_at(
            &mut file,
            word(row, 3).into(),
            RECORD_BYTES as u64,
        )?),
        None => None,
    };
    let normal = moves_of(
        [value(&parameters, 2), value(&parameters, 3)],
        [value(&slicer, 2), value(&slicer, 3)],
        [value(&parameters, 4), value(&slicer, 5)],
        [value(&slicer, 11), value(&slicer, 12), value(&slicer, 6)],
    );
    let bottom = first.map_or(normal, |first| {
        moves_of(
            [value(&parameters, 0), value(&parameters, 1)],
            [value(&slicer, 0), value(&slicer, 1)],
            [value(&first, 4), value(&first, 6)],
            [value(&first, 9), value(&first, 7), value(&first, 8)],
        )
    });
    let settings = PrintSettings {
        machine,
        screen: Screen {
            pixels,
            size_mm: [number(header, 1), number(header, 2)],
            mirrored: word(header, 12) != 0,
        },
        build_height_mm: number(header, 3),
        layer_mm: number(header, 5),
        exposure_s: number(&parameters, 11),
        exposures: heights.exposures(),
        support_exposure_s: None,
        bottom_exposure_s: number(&parameters, 12),
        bottom_layers: word(header, 6),
        transition_layers: word(&slicer, 16),
        bottom,
        normal,
        edges: Edges {
            smooth: true,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: String::new(),
        resin_maker: String::new(),
        resin_type: String::new(),
        film: String::new(),
        light_power: light_power(f64::from(word(header, 16) & 0xFFFF)),
        bottom_light_power: light_power(f64::from(word(header, 16) >> 16)),
        density_g_ml: density(number(&parameters, 6), number(&parameters, 5)),
        vat_celsius: 0.0,
        file: FileKind {
            format: Format::CxdlpV4 { pairs },
            ending: ending_of(name),
        },
    };
    let count = heights.count();
    let opened = CxdlpV4File {
        file,
        codes,
        heights,
        pixels,
        pairs,
    };
    Ok((settings, count, opened))
}

/// The movement of the two stages of the lift, as the file has them: the whole distance and the
/// speed of the first, then the second. Speeds of the way down are that far from the film and
/// that next to it; rests are those before exposure, before the lift and after it.
fn moves_of(
    [whole_mm, speed]: [f64; 2],
    [second_mm, second_speed]: [f64; 2],
    [down, last_down]: [f64; 2],
    [before_exposure_s, before_lift_s, after_lift_s]: [f64; 3],
) -> Moves {
    let travel = |height_mm, mm_min: f64| Travel {
        height_mm,
        speed_mm_s: mm_min / 60.0,
    };
    let (lift, down_speed_mm_s) = if second_mm > 0.0 {
        (
            [
                travel(micron(whole_mm - second_mm), speed),
                travel(second_mm, second_speed),
            ],
            [down / 60.0, last_down / 60.0],
        )
    } else {
        (
            [travel(whole_mm, speed), travel(0.0, 0.0)],
            [down / 60.0, 0.0],
        )
    };
    Moves {
        lift,
        down_speed_mm_s,
        rest_before_exposure_s: before_exposure_s,
        rest_before_lift_s: before_lift_s,
        rest_after_lift_s: after_lift_s,
    }
}
