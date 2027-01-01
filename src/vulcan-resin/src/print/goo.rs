// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The `.goo` form, version 3.0, and `.prz`, the same under another ending: a header with two
//! pictures and the settings, then each layer with its own settings, then a mark. Numbers have
//! the high byte first. Translated from UVtools (AGPL-3.0), `GooFile.cs`.

mod code;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::bytes::{density, ending_of, field_text, shortest, text_field};
use super::form::{Form, Holds, Job, Moving, Resting, WriteSeek};
use super::reader::Heights;
use super::scene::micron;
use super::{
    Exposures, FileKind, Format, Moves, Picture, PrintError, PrintSettings, Row, TimesWay, Travel,
};
use crate::raster::{Edges, LayerRuns, Run, Screen};

/// The sizes of the two preview pictures, smallest first.
const PICTURE_SIZES: [[u32; 2]; 2] = [[116, 116], [290, 290]];

const VERSION: &str = "V3.0";

/// What follows the version and what ends the file.
const MAGIC: [u8; 8] = [0x07, 0x00, 0x00, 0x00, 0x44, 0x4C, 0x50, 0x00];

/// What follows each picture and each part of a layer.
const DELIMITER: [u8; 2] = [0x0D, 0x0A];

/// Bytes of the header, so also where the first layer starts.
const HEADER_BYTES: u32 = 195_477;

/// Bytes of a layer's entry ahead of its code.
const ENTRY_BYTES: usize = 70;

/// Bytes of the file's end: three of padding and the mark.
const FOOTER_BYTES: usize = 3 + MAGIC.len();

/// A date that does not change, so that equal prints give equal files.
const CREATE_TIME: &str = "2000-01-01 00:00:00";

/// Full power of the light.
const LIGHT_POWER: u16 = 255;

/// The delay mode in which each rest has its own field.
const REST_TIMES: u8 = 1;

/// The anti-aliasing level stated for smooth and for plain edges.
const SMOOTH_LEVEL: u16 = 8;
const PLAIN_LEVEL: u16 = 1;

/// The writer of the form. It holds every setting of the movement.
pub(super) struct Goo {
    /// Whether a layer may code a pixel by its difference from the last; `.prz` files may not.
    pub differences: bool,
}

impl Form for Goo {
    fn holds(&self) -> Holds {
        Holds {
            moving: Moving::Full,
            second_stage: true,
            resting: Resting::Each,
            fades_from_first: false,
            least_grey: 1,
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

    fn code(&self, runs: &LayerRuns) -> Vec<u8> {
        code::encode(runs, self.differences)
    }

    fn write(
        &self,
        out: &mut dyn WriteSeek,
        job: &Job<'_>,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> io::Result<bool> {
        out.write_all(&header(job))?;
        let count = job.layers.facts.len() as u32;
        for (row, code) in job.layers.rows.iter().zip(job.layers.codes()?) {
            if !step(row.layer as f32 / count as f32) {
                return Ok(false);
            }
            let code = code?;
            out.write_all(&entry(job.settings, *row, code.len() as u32))?;
            out.write_all(&code)?;
            out.write_all(&DELIMITER)?;
        }
        out.write_all(&[0; 3])?;
        out.write_all(&MAGIC)?;
        Ok(true)
    }
}

/// The distance, millimetres, and the speed, millimetres per minute, of the four stages in the
/// order the format names them: the two of the lift, then the two of the way down. The plate
/// comes down the far distance first and the one near the film last. Without a second lift the
/// first way down is the whole movement.
fn stages(moves: &Moves) -> [[f32; 2]; 4] {
    let [near, far] = moves.lift;
    let [first_down, last_down] = moves.down_speed_mm_s;
    let stage = |height_mm: f64, speed_mm_s: f64| [height_mm as f32, (speed_mm_s * 60.0) as f32];
    let [first_height, last_height] = if far.height_mm > 0.0 {
        [far.height_mm, near.height_mm]
    } else {
        [near.height_mm, 0.0]
    };
    [
        stage(near.height_mm, near.speed_mm_s),
        stage(far.height_mm, far.speed_mm_s),
        stage(first_height, first_down),
        stage(last_height, last_down),
    ]
}

fn header(job: &Job<'_>) -> Vec<u8> {
    let settings = job.settings;
    let screen = &settings.screen;
    let mut out = Vec::with_capacity(HEADER_BYTES as usize);
    out.extend_from_slice(VERSION.as_bytes());
    out.extend_from_slice(&MAGIC);
    text_field(&mut out, "Vulcan Slicer", 32);
    text_field(&mut out, env!("CARGO_PKG_VERSION"), 24);
    text_field(&mut out, CREATE_TIME, 24);
    text_field(&mut out, &settings.machine, 32);
    // The kind of machine, as the source states it where it knows no other.
    text_field(&mut out, "DLP", 32);
    text_field(&mut out, &settings.resin, 32);
    let level = if settings.edges.smooth || !settings.exposures.shades.is_empty() {
        SMOOTH_LEVEL
    } else {
        PLAIN_LEVEL
    };
    // The anti-aliasing level, the grey level and the blur level.
    u16s(&mut out, &[level, 1, 0]);
    for picture in job.pictures {
        rgb565(&mut out, picture);
        out.extend_from_slice(&DELIMITER);
    }
    u32s(&mut out, &[job.layers.rows.len() as u32]);
    u16s(&mut out, &screen.pixels.map(|pixels| pixels as u16));
    // Mirrored in x and in y.
    out.extend_from_slice(&[u8::from(screen.mirrored), 0]);
    f32s(
        &mut out,
        &[
            screen.size_mm[0] as f32,
            screen.size_mm[1] as f32,
            settings.build_height_mm as f32,
            settings.layer_mm as f32,
            settings.exposure_s as f32,
        ],
    );
    out.push(REST_TIMES);
    let (bottom, normal) = (&settings.bottom, &settings.normal);
    f32s(
        &mut out,
        &[
            // The light-off delay of the other mode.
            0.0,
            bottom.rest_before_lift_s as f32,
            bottom.rest_after_lift_s as f32,
            bottom.rest_before_exposure_s as f32,
            normal.rest_before_lift_s as f32,
            normal.rest_after_lift_s as f32,
            normal.rest_before_exposure_s as f32,
            settings.bottom_exposure_s as f32,
        ],
    );
    u32s(&mut out, &[settings.bottom_layers]);
    let (bottom, normal) = (stages(bottom), stages(normal));
    // The first lift and the first way down, then the second of each; in every group the bottom
    // layers ahead of the normal ones.
    for stage in [0, 2, 1, 3] {
        f32s(&mut out, &bottom[stage]);
        f32s(&mut out, &normal[stage]);
    }
    u16s(&mut out, &[LIGHT_POWER, LIGHT_POWER]);
    // Whether each layer's own entry counts instead of the settings of this header, which only a
    // height that repeats needs: UVtools warns that some printers start at a wrong height when the
    // entries count. Otherwise the printer works out the transition layers from their number.
    out.push(u8::from(job.layers.rows.len() > job.layers.facts.len()));
    u32s(&mut out, &[job.time_s.round() as u32]);
    // The volume in cubic millimetres, the weight in grams and the cost.
    f32s(
        &mut out,
        &[
            (job.resin_ml * 1000.0) as f32,
            (job.resin_ml * settings.density_g_ml) as f32,
            0.0,
        ],
    );
    text_field(&mut out, "$", 8);
    u32s(&mut out, &[HEADER_BYTES]);
    // A layer holds 256 greys.
    out.push(1);
    u16s(&mut out, &[settings.transition_layers as u16]);
    out
}

/// The entry of `row`, ahead of its code of `code_bytes` bytes.
fn entry(settings: &PrintSettings, row: Row, code_bytes: u32) -> Vec<u8> {
    let (lit_s, moves) = settings.of_row(row);
    let mut out = Vec::with_capacity(ENTRY_BYTES);
    // No pause.
    u16s(&mut out, &[0]);
    f32s(
        &mut out,
        &[
            settings.build_height_mm as f32,
            micron(f64::from(row.layer + 1) * settings.layer_mm) as f32,
            lit_s as f32,
            0.0,
            moves.rest_before_lift_s as f32,
            moves.rest_after_lift_s as f32,
            moves.rest_before_exposure_s as f32,
        ],
    );
    for stage in stages(&moves) {
        f32s(&mut out, &stage);
    }
    u16s(&mut out, &[LIGHT_POWER]);
    out.extend_from_slice(&DELIMITER);
    u32s(&mut out, &[code_bytes]);
    out
}

/// A picture in 16 bits a dot, five of red, six of green and five of blue, laid over black.
fn rgb565(out: &mut Vec<u8>, picture: &Picture) {
    for dot in picture.rgba.as_chunks::<4>().0 {
        let [red, green, blue] =
            [0, 1, 2].map(|colour| u16::from(dot[colour]) * u16::from(dot[3]) / 255);
        u16s(out, &[(red >> 3) << 11 | (green >> 2) << 5 | blue >> 3]);
    }
}

fn u16s(out: &mut Vec<u8>, values: &[u16]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

fn u32s(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

fn f32s(out: &mut Vec<u8>, values: &[f32]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

/// The fields of the header or of a layer's entry, read in their order. The bytes hold every
/// field that is asked for.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let (first, rest) = self.0.split_at(N);
        self.0 = rest;
        let mut bytes = [0; N];
        bytes.copy_from_slice(first);
        bytes
    }

    fn skip(&mut self, count: usize) {
        self.0 = &self.0[count..];
    }

    fn u8(&mut self) -> u8 {
        u8::from_be_bytes(self.bytes())
    }

    fn u16(&mut self) -> u16 {
        u16::from_be_bytes(self.bytes())
    }

    fn u32(&mut self) -> u32 {
        u32::from_be_bytes(self.bytes())
    }

    /// A 32-bit number, as [`shortest`] gives it.
    fn number(&mut self) -> f64 {
        shortest(f32::from_be_bytes(self.bytes()))
    }

    /// The text of a field of `N` bytes, up to its first zero.
    fn text<const N: usize>(&mut self) -> String {
        field_text(&self.bytes::<N>())
    }
}

/// A `.goo` or `.prz` file whose layers are read as they are asked for.
pub(super) struct GooFile {
    file: BufReader<File>,
    pixels: u32,
    /// Where each row's code starts, bytes from the file's start, and how long it is.
    codes: Vec<(u64, u32)>,
    /// The layers the rows make.
    pub(super) heights: Heights,
}

impl GooFile {
    /// The runs of row `number`, counted from 0. `None` when there is no such row, or its code
    /// cannot be read or is damaged.
    pub fn row(&mut self, number: u32) -> Option<Vec<Run>> {
        let &(start, length) = self.codes.get(number as usize)?;
        let mut data = vec![0; length as usize];
        self.file.seek(SeekFrom::Start(start)).ok()?;
        self.file.read_exact(&mut data).ok()?;
        code::decode(&data, self.pixels)
    }
}

/// Reads the settings, the number of layers and where the layers are from `file`, whose name
/// `name` gives the ending. Rows at one height are one layer.
pub(super) fn open(
    mut file: BufReader<File>,
    name: &str,
) -> Result<(PrintSettings, u32, GooFile), PrintError> {
    let not_a_print_file = || PrintError::NotAPrintFile {
        file: name.to_owned(),
    };
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::UnexpectedEof => not_a_print_file(),
        _ => PrintError::io(Path::new(name), &error),
    };
    let file_bytes = file.seek(SeekFrom::End(0)).map_err(failed)?;
    file.rewind().map_err(failed)?;
    let mut header = vec![0; HEADER_BYTES as usize];
    file.read_exact(&mut header).map_err(failed)?;
    let (mut settings, rows, first) = read_header(&header, name).ok_or_else(not_a_print_file)?;

    // Each entry is read before the next is counted on, so a count that the file does not hold
    // ends at its end.
    let mut codes = Vec::new();
    let mut lit = Vec::new();
    let mut at = u64::from(first);
    for _ in 0..rows {
        let mut entry = [0; ENTRY_BYTES];
        file.seek(SeekFrom::Start(at)).map_err(failed)?;
        file.read_exact(&mut entry).map_err(failed)?;
        // The pause and where it stops stand ahead of the height, and the exposure after it.
        let mut fields = Fields(&entry[6..]);
        lit.push((fields.u32(), fields.number()));
        let length = Fields(&entry[ENTRY_BYTES - 4..]).u32();
        let start = at + ENTRY_BYTES as u64;
        at = start + u64::from(length) + DELIMITER.len() as u64;
        if at > file_bytes {
            return Err(not_a_print_file());
        }
        codes.push((start, length));
    }
    let mut footer = [0; FOOTER_BYTES];
    file.seek(SeekFrom::Start(at)).map_err(failed)?;
    file.read_exact(&mut footer).map_err(failed)?;
    if footer[3..] != MAGIC {
        return Err(not_a_print_file());
    }
    let [width, height] = settings.screen.pixels;
    let heights = Heights::of(lit);
    settings.exposures = heights.exposures();
    let layers = heights.count();
    let goo = GooFile {
        file,
        pixels: width * height,
        codes,
        heights,
    };
    Ok((settings, layers, goo))
}

/// The settings, the number of layers and where the first one starts, as `header` states them.
/// `None` when it is not the header of this form.
fn read_header(header: &[u8], name: &str) -> Option<(PrintSettings, u32, u32)> {
    let mut fields = Fields(header);
    if fields.bytes::<4>() != *VERSION.as_bytes() || fields.bytes() != MAGIC {
        return None;
    }
    // The program, its version and when it wrote the file.
    fields.skip(32 + 24 + 24);
    let machine = fields.text::<32>();
    fields.skip(32);
    let resin = fields.text::<32>();
    let level = fields.u16();
    // The grey and blur levels, then the two pictures with their delimiters.
    let pictures: usize = PICTURE_SIZES
        .iter()
        .map(|[width, height]| (width * height * 2) as usize + DELIMITER.len())
        .sum();
    fields.skip(4 + pictures);
    let layers = fields.u32();
    let pixels = [u32::from(fields.u16()), u32::from(fields.u16())];
    if pixels.contains(&0) {
        return None;
    }
    let mirrored = fields.u8() != 0;
    fields.skip(1);
    let size_mm = [fields.number(), fields.number()];
    let build_height_mm = fields.number();
    let layer_mm = fields.number();
    let exposure_s = fields.number();
    // In the other mode the rest fields are not what the printer goes by.
    let timed = fields.u8() == REST_TIMES;
    fields.number();
    let mut rests = [0.0; 6].map(|_| fields.number());
    if !timed {
        rests = [0.0; 6];
    }
    let bottom_exposure_s = fields.number();
    let bottom_layers = fields.u32();
    // Sixteen numbers: by group, then bottom ahead of normal, then distance and speed.
    let moved = [0.0; 16].map(|_| fields.number());
    // The light power, whether layers have their own settings and the print time.
    fields.skip(2 + 2 + 1 + 4);
    let volume_mm3 = fields.number();
    let grams = fields.number();
    // The cost and its currency.
    fields.skip(4 + 8);
    let first = fields.u32();
    fields.skip(1);
    let transition_layers = u32::from(fields.u16());

    let moves = |of: usize, rests: &[f64]| {
        let travel = |group: usize| Travel {
            height_mm: moved[group * 4 + of * 2],
            speed_mm_s: moved[group * 4 + of * 2 + 1] / 60.0,
        };
        Moves {
            lift: [travel(0), travel(2)],
            down_speed_mm_s: [travel(1).speed_mm_s, travel(3).speed_mm_s],
            rest_before_lift_s: rests[0],
            rest_after_lift_s: rests[1],
            rest_before_exposure_s: rests[2],
        }
    };
    let density_g_ml = density(grams, volume_mm3 / 1000.0);
    let ending = ending_of(name);
    let settings = PrintSettings {
        machine,
        screen: Screen {
            pixels,
            size_mm,
            mirrored,
        },
        build_height_mm,
        layer_mm,
        exposure_s,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s,
        bottom_layers,
        transition_layers,
        bottom: moves(0, &rests[..3]),
        normal: moves(1, &rests[3..]),
        edges: Edges {
            smooth: level > PLAIN_LEVEL,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin,
        resin_maker: String::new(),
        resin_type: String::new(),
        film: String::new(),
        density_g_ml,
        vat_celsius: 0.0,
        file: FileKind {
            format: Format::Goo,
            ending,
        },
    };
    Some((settings, layers, first))
}
