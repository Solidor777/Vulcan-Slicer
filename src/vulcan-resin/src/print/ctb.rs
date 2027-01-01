// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
// Translated from UVtools (AGPL-3.0-only)
//! Plain `.ctb` files, written in version 3 and read in versions 2 and 3. After `ChituboxFile` of
//! UVtools, the program that documents the form by reading and writing it. All numbers are
//! little-endian. Speeds in the file are millimetres per minute.
//!
//! The file has one pause for each layer, which counts from the end of the exposure before it and
//! so covers the movement too. The pause written is the rest plus the time of the movement, by
//! `LightOffDelayC` of UVtools' `OperationCalculator`.

mod code;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::bytes::{Table, density, ending_of, number, word};
use super::form::{Form, Holds, Job, Moving, Resting, WriteSeek};
use super::reader::Heights;
use super::{FileKind, Format, Moves, PrintError, PrintSettings, TimesWay, Travel};
use crate::raster::{Edges, LayerRuns, Run, Screen};

/// What a file opens with.
pub(super) const MAGIC: u32 = 0x12FD_0086;

/// The version written.
const VERSION: u32 = 3;

/// The versions read. A later one has tables of its own.
const VERSIONS: [u32; 2] = [2, VERSION];

/// The number the layers are scrambled with, which the header states openly. The source draws it
/// at random; here it is one fixed number, so that the same project gives the same file.
const KEY: u32 = 0x5643_5342;

/// The pictures, the large one first.
const PICTURE_SIZES: [[u32; 2]; 2] = [[400, 300], [200, 125]];

const HEADER_BYTES: u32 = 112;
const PICTURE_HEAD_BYTES: u32 = 32;
const PARAMETER_BYTES: u32 = 60;
/// The slicer's table without the machine's name, which follows it.
const SLICER_BYTES: u32 = 76;
/// A row of the layer table.
const ROW_BYTES: u32 = 36;
/// What stands before each layer's data from version 3: its row again and twelve further words.
const LONG_ROW_BYTES: u32 = 84;

/// The bytes of one page. A row states where its data lies as a page and a place in it, which
/// reaches past the 4 GB of a 32-bit place.
const PAGE_BYTES: u64 = 1 << 32;

/// The duty of the light source: full.
const FULL_LIGHT: u16 = 255;

/// The version of the program that the source's notes give for files of version 3.
const SOFTWARE_VERSION: u32 = 0x0106_0300;

/// The writer of version 3.
pub(super) struct Ctb;

impl Form for Ctb {
    fn holds(&self) -> Holds {
        Holds {
            moving: Moving::BottomLift,
            second_stage: false,
            resting: Resting::OnePause,
            fades_from_first: false,
            least_grey: 1,
            transitions: true,
            whole_numbers: false,
        }
    }

    fn picture_sizes(&self) -> &'static [[u32; 2]] {
        &PICTURE_SIZES
    }

    fn most_bytes(&self) -> Option<u64> {
        None
    }

    fn ways(&self) -> &'static [TimesWay] {
        &[TimesWay::One, TimesWay::Again, TimesWay::Grey]
    }

    fn nearest_grey(&self, grey: u8) -> u8 {
        code::nearest_grey(grey)
    }

    fn code(&self, runs: &LayerRuns) -> Vec<u8> {
        code::encode(runs)
    }

    fn write(
        &self,
        out: &mut dyn WriteSeek,
        job: &Job<'_>,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> io::Result<bool> {
        let (settings, layers) = (job.settings, job.layers);
        let (count, rows) = (layers.facts.len() as u32, layers.rows.len() as u32);
        out.seek(SeekFrom::Start(HEADER_BYTES.into()))?;

        let mut picture_at = [0; 2];
        for (at, picture) in picture_at.iter_mut().zip(job.pictures) {
            *at = position(out)?;
            let data = code::picture(&picture.rgba);
            let mut head = Table::default();
            head.u32(picture.size[0]);
            head.u32(picture.size[1]);
            head.u32(*at + PICTURE_HEAD_BYTES);
            head.u32(data.len() as u32);
            head.zeros(4 * 4);
            out.write_all(&head.0)?;
            out.write_all(&data)?;
        }
        let parameters_at = position(out)?;
        out.write_all(&parameters(job))?;
        let slicer_at = position(out)?;
        out.write_all(&slicer(settings, slicer_at + SLICER_BYTES))?;
        out.write_all(settings.machine.as_bytes())?;

        // The layer table is written last, when the places of the layers are known.
        let table_at = position(out)?;
        out.seek(SeekFrom::Current(
            (u64::from(ROW_BYTES) * u64::from(rows)) as i64,
        ))?;
        let mut table = Table::default();
        for ((number, picture), data) in (0..).zip(&layers.rows).zip(layers.codes()?) {
            let index = picture.layer;
            if !step(index as f32 / count as f32) {
                return Ok(false);
            }
            let mut data = data?;
            // A layer's code is scrambled by the number of its row.
            code::scramble(&mut data, KEY, number);
            let (lit_s, moves) = settings.of_row(*picture);
            let lift = moves.lift[0];
            let place = out.stream_position()? + u64::from(LONG_ROW_BYTES);
            let [page, address] = page_of(place);
            let mut row = Table::default();
            row.f32(f64::from(index + 1) * settings.layer_mm);
            row.f32(lit_s);
            row.f32(pause_s(&moves));
            row.u32(address);
            row.u32(data.len() as u32);
            row.u32(page);
            row.u32(LONG_ROW_BYTES);
            row.zeros(2 * 4);
            table.0.extend_from_slice(&row.0);
            // The long row: the row, the bytes of both and the data, the movement and the light.
            row.u32(LONG_ROW_BYTES + data.len() as u32);
            row.f32(lift.height_mm);
            row.f32(lift.speed_mm_s * 60.0);
            row.zeros(2 * 4);
            row.f32(moves.down_speed_mm_s[0] * 60.0);
            // No second stage of the way down and no rests of their own.
            row.zeros(5 * 4);
            row.f32(FULL_LIGHT.into());
            out.write_all(&row.0)?;
            out.write_all(&data)?;
        }
        out.seek(SeekFrom::Start(table_at.into()))?;
        out.write_all(&table.0)?;

        let screen = &settings.screen;
        let mut header = Table::default();
        header.u32(MAGIC);
        header.u32(VERSION);
        header.f32(screen.size_mm[0]);
        header.f32(screen.size_mm[1]);
        header.f32(settings.build_height_mm);
        header.zeros(2 * 4);
        header.f32(f64::from(count) * settings.layer_mm);
        header.f32(settings.layer_mm);
        header.f32(settings.exposure_s);
        header.f32(settings.bottom_exposure_s);
        header.f32(pause_s(&settings.normal));
        header.u32(settings.bottom_layers);
        header.u32(screen.pixels[0]);
        header.u32(screen.pixels[1]);
        header.u32(picture_at[0]);
        header.u32(table_at);
        header.u32(rows);
        header.u32(picture_at[1]);
        header.u32(job.time_s.round() as u32);
        header.u32(screen.mirrored.into());
        header.u32(parameters_at);
        header.u32(PARAMETER_BYTES);
        // Each row is in the file once; the greys are in its code.
        header.u32(1);
        header.u16(FULL_LIGHT);
        header.u16(FULL_LIGHT);
        header.u32(KEY);
        header.u32(slicer_at);
        header.u32(SLICER_BYTES);
        out.seek(SeekFrom::Start(0))?;
        out.write_all(&header.0)?;
        Ok(true)
    }
}

/// Where `out` stands, for a table ahead of the layers, which is far inside the first page.
fn position(out: &mut dyn WriteSeek) -> io::Result<u32> {
    u32::try_from(out.stream_position()?).map_err(|_| io::ErrorKind::FileTooLarge.into())
}

/// The page of the byte at `place` in the file, and its place in that page.
fn page_of(place: u64) -> [u32; 2] {
    [(place / PAGE_BYTES) as u32, (place % PAGE_BYTES) as u32]
}

/// The seconds the plate takes to lift and to come back down.
fn move_s(moves: &Moves) -> f64 {
    let lift = moves.lift[0];
    [lift.speed_mm_s, moves.down_speed_mm_s[0]]
        .into_iter()
        .filter(|&speed| speed > 0.0)
        .map(|speed| lift.height_mm / speed)
        .sum()
}

/// The pause the file states, seconds, to the hundredth as the source states it.
fn pause_s(moves: &Moves) -> f64 {
    let rests_s = moves.rest_before_exposure_s + moves.rest_before_lift_s + moves.rest_after_lift_s;
    ((rests_s + move_s(moves)) * 100.0).round() / 100.0
}

/// The print parameters.
fn parameters(job: &Job<'_>) -> Vec<u8> {
    let settings = job.settings;
    let (bottom, normal) = (&settings.bottom, &settings.normal);
    let mut table = Table::default();
    for moves in [bottom, normal] {
        table.f32(moves.lift[0].height_mm);
        table.f32(moves.lift[0].speed_mm_s * 60.0);
    }
    table.f32(normal.down_speed_mm_s[0] * 60.0);
    table.f32(job.resin_ml);
    table.f32(job.resin_ml * settings.density_g_ml);
    // The cost is not known.
    table.f32(0.0);
    table.f32(pause_s(bottom));
    table.f32(pause_s(normal));
    table.u32(settings.bottom_layers);
    table.zeros(4 * 4);
    table.0
}

/// The slicer's table. The machine's name follows it, at `name_at`.
fn slicer(settings: &PrintSettings, name_at: u32) -> Vec<u8> {
    // Without smooth or blurred edges a layer holds no greys.
    let greys = settings.edges.smooth || settings.edges.blur_mm > 0.0;
    let mut table = Table::default();
    // No second stages and no rest at the top of the lift.
    table.zeros(7 * 4);
    table.u32(name_at);
    table.u32(settings.machine.len() as u32);
    // The mark of the greys, a padding, and that each layer's own values count.
    table
        .0
        .extend_from_slice(&[if greys { 0x0F } else { 0x07 }, 0, 0, 0x30]);
    // No date.
    table.u32(0);
    table.u32(if greys { 16 } else { 1 });
    table.u32(SOFTWARE_VERSION);
    table.zeros(2 * 4);
    table.u32(settings.transition_layers);
    table.zeros(3 * 4);
    table.0
}

/// An opened file: where each row lies and how it is scrambled.
pub(super) struct CtbFile {
    file: BufReader<File>,
    /// The place and length of each row's data.
    places: Vec<(u64, u32)>,
    /// The layers the rows make.
    pub(super) heights: Heights,
    key: u32,
    pixels: u32,
}

impl CtbFile {
    /// The runs of row `number`, counted from 0; `None` when the file does not hold it.
    pub(super) fn row(&mut self, number: u32) -> Option<Vec<Run>> {
        let &(place, length) = self.places.get(number as usize)?;
        let mut data = vec![0; length as usize];
        self.file.seek(SeekFrom::Start(place)).ok()?;
        self.file.read_exact(&mut data).ok()?;
        code::scramble(&mut data, self.key, number);
        code::decode(&data, self.pixels)
    }
}

/// Opens `file`, whose name is `name`: its settings, its number of layers and what reads them.
/// Rows at one height are one layer.
pub(super) fn open(
    mut file: BufReader<File>,
    name: &str,
) -> Result<(PrintSettings, u32, CtbFile), PrintError> {
    let failed = |error: io::Error| PrintError::io(Path::new(name), &error);
    let broken = || PrintError::NotAPrintFile {
        file: name.to_owned(),
    };
    let size = file.seek(SeekFrom::End(0)).map_err(failed)?;
    let mut bytes_at = |place: u64, length: u64| -> Result<Vec<u8>, PrintError> {
        if place.checked_add(length).is_none_or(|end| end > size) {
            return Err(broken());
        }
        let mut bytes = vec![0; length as usize];
        file.seek(SeekFrom::Start(place)).map_err(failed)?;
        file.read_exact(&mut bytes).map_err(failed)?;
        Ok(bytes)
    };

    let header = bytes_at(0, HEADER_BYTES.into())?;
    if word(&header, 0) != MAGIC || !VERSIONS.contains(&word(&header, 1)) {
        return Err(broken());
    }
    let pixels = [word(&header, 13), word(&header, 14)];
    let area = pixels[0].checked_mul(pixels[1]).filter(|&area| area > 0);
    let area = area.ok_or_else(broken)?;
    let [parameters_at, slicer_at] = [word(&header, 21), word(&header, 26)];
    if parameters_at == 0 || slicer_at == 0 {
        return Err(broken());
    }
    let parameters = bytes_at(parameters_at.into(), PARAMETER_BYTES.into())?;
    let slicer = bytes_at(slicer_at.into(), SLICER_BYTES.into())?;
    let machine = bytes_at(word(&slicer, 7).into(), word(&slicer, 8).into())?;

    let count = word(&header, 17);
    let rows = bytes_at(
        word(&header, 16).into(),
        u64::from(count) * u64::from(ROW_BYTES),
    )?;
    let rows = rows.as_chunks::<{ ROW_BYTES as usize }>().0;
    let heights = Heights::of(rows.iter().map(|row| (word(row, 0), number(row, 1))));
    let places: Vec<(u64, u32)> = rows
        .iter()
        .map(|row| {
            let place = u64::from(word(row, 5)) * PAGE_BYTES + u64::from(word(row, 3));
            (place, word(row, 4))
        })
        .collect();
    let past_end = |&(place, length): &(u64, u32)| place.saturating_add(length.into()) > size;
    if places.iter().any(past_end) {
        return Err(broken());
    }

    // The bottom layers have their own lift and pause; the way down is one for all.
    let moves = |height, speed, pause| {
        let mut moves = Moves {
            lift: [
                Travel {
                    height_mm: number(&parameters, height),
                    speed_mm_s: number(&parameters, speed) / 60.0,
                },
                Travel {
                    height_mm: 0.0,
                    speed_mm_s: 0.0,
                },
            ],
            down_speed_mm_s: [number(&parameters, 4) / 60.0, 0.0],
            rest_before_exposure_s: 0.0,
            rest_before_lift_s: 0.0,
            rest_after_lift_s: 0.0,
        };
        moves.rest_before_exposure_s = (number(&parameters, pause) - move_s(&moves)).max(0.0);
        moves
    };
    let (volume_ml, weight_g) = (number(&parameters, 5), number(&parameters, 6));
    let density_g_ml = density(weight_g, volume_ml);
    let ending = ending_of(name);
    let settings = PrintSettings {
        machine: String::from_utf8_lossy(&machine).into_owned(),
        screen: Screen {
            pixels,
            size_mm: [number(&header, 2), number(&header, 3)],
            mirrored: word(&header, 20) != 0,
        },
        build_height_mm: number(&header, 4),
        layer_mm: number(&header, 8),
        exposure_s: number(&header, 9),
        exposures: heights.exposures(),
        support_exposure_s: None,
        bottom_exposure_s: number(&header, 10),
        bottom_layers: word(&header, 12),
        transition_layers: word(&slicer, 15),
        bottom: moves(0, 1, 8),
        normal: moves(2, 3, 9),
        edges: Edges {
            smooth: word(&slicer, 11) > 1,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: String::new(),
        resin_maker: String::new(),
        resin_type: String::new(),
        film: String::new(),
        density_g_ml,
        vat_celsius: 0.0,
        file: FileKind {
            format: Format::Ctb,
            ending,
        },
    };
    let count = heights.count();
    let opened = CtbFile {
        file,
        places,
        heights,
        key: word(&header, 25),
        pixels: area,
    };
    Ok((settings, count, opened))
}
