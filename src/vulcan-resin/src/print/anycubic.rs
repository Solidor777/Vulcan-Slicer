// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
// Translated from UVtools (AGPL-3.0-only)
//! The files of the older Anycubic printers, `.pws` to `.m5sp`, in versions 1 to 518. After
//! `AnycubicFile` of UVtools, the program that documents these forms by reading and writing them.

mod planes;
mod tables;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use self::tables::{Addresses, LAYER_ROW_BYTES, NAMED_BYTES, named};
use super::bytes::{density, ending_of, field_text, number, word};
use super::form::{Form, Holds, Job, Moving, Resting, WriteSeek};
use super::{
    Exposures, FileKind, Format, Moves, PrintError, PrintSettings, TimesWay, Travel, code,
};
use crate::raster::{Edges, LayerRuns, Run, Screen};

/// The pictures: the first of all versions, and the second of 518.
const PICTURE_SIZES: [[u32; 2]; 2] = [[224, 168], [330, 190]];

/// The versions that are read.
const VERSIONS: [u32; 5] = [1, 515, 516, 517, 518];

/// The writer of one version.
pub(super) struct Anycubic {
    /// The version written: 1, 516, 517 or 518.
    pub(super) version: u32,
    /// Whether a layer is pictures of lit and dark, as in files that end in `pws`.
    pub(super) on_off: bool,
}

impl Form for Anycubic {
    fn holds(&self) -> Holds {
        let full = self.version >= 516;
        Holds {
            moving: if full {
                Moving::Full
            } else {
                Moving::BottomLift
            },
            second_stage: full,
            resting: Resting::OneBeforeExposure,
            fades_from_first: false,
            least_grey: if self.on_off { planes::LEAST_GREY } else { 1 },
            transitions: true,
            whole_numbers: false,
            light_power: false,
        }
    }

    fn picture_sizes(&self) -> &'static [[u32; 2]] {
        if self.version >= 518 {
            &PICTURE_SIZES
        } else {
            &PICTURE_SIZES[..1]
        }
    }

    fn most_bytes(&self) -> Option<u64> {
        Some(u32::MAX.into())
    }

    fn ways(&self) -> &'static [TimesWay] {
        &[TimesWay::One, TimesWay::Grey]
    }

    fn code(&self, runs: &LayerRuns) -> Vec<u8> {
        if self.on_off {
            planes::encode(runs)
        } else {
            code::encode(runs)
        }
    }

    fn nearest_grey(&self, grey: u8) -> u8 {
        if self.on_off {
            planes::nearest_grey(grey)
        } else {
            code::nearest_grey(grey)
        }
    }

    fn write(
        &self,
        out: &mut dyn WriteSeek,
        job: &Job<'_>,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> io::Result<bool> {
        let (settings, layers, version) = (job.settings, job.layers, self.version);
        let count = layers.facts.len() as u32;
        // Without smooth or blurred edges a layer holds no greys, which the format states as 1.
        let greys = settings.edges.smooth || settings.edges.blur_mm > 0.0;
        let anti_aliasing = match (self.on_off, greys) {
            (true, _) => u32::from(planes::PLANES),
            (false, true) => 16,
            (false, false) => 1,
        };

        let mut at = Addresses {
            header: tables::mark_bytes(version),
            ..Addresses::default()
        };
        out.seek(SeekFrom::Start(at.header.into()))?;
        out.write_all(&header(version, job, anti_aliasing))?;
        let mut pictures = job.pictures.iter();
        if let Some(picture) = pictures.next() {
            at.preview = position(out)?;
            out.write_all(&tables::preview(picture.size, &picture.rgba))?;
        }
        if version >= 515 {
            at.colors = position(out)?;
            out.write_all(&tables::colour_table(anti_aliasing))?;
        }
        at.layer_table = position(out)?;
        // The layer table is written last, when the places of the layers are known.
        let table_bytes = NAMED_BYTES + 4 + LAYER_ROW_BYTES * count;
        out.seek(SeekFrom::Current(table_bytes.into()))?;

        if version >= 516 {
            at.extra = position(out)?;
            out.write_all(&extra(settings))?;
            at.machine = position(out)?;
            let machine = tables::Machine {
                name: &settings.machine,
                on_off: self.on_off,
                size_mm: settings.screen.size_mm,
                height_mm: settings.build_height_mm,
                pixels: settings.screen.pixels,
                newest_version: newest_version(&settings.file.ending),
            };
            out.write_all(&tables::machine(version, &machine))?;
        }
        if version >= 517 {
            at.software = position(out)?;
            out.write_all(&tables::software())?;
            at.model = position(out)?;
            out.write_all(&tables::model(f64::from(count) * settings.layer_mm))?;
        }
        if version >= 518 {
            at.sub_layers = position(out)?;
            out.seek(SeekFrom::Current(tables::sub_layers_bytes(count).into()))?;
            if let Some(picture) = pictures.next() {
                at.preview2 = position(out)?;
                out.write_all(&tables::preview2(picture.size, &picture.rgba))?;
            }
        }
        at.layer_data = position(out)?;

        let mut places = Vec::with_capacity(layers.facts.len());
        for (index, data) in (0..count).zip(layers.codes()?) {
            if !step(index as f32 / count as f32) {
                return Ok(false);
            }
            let data = data?;
            places.push([position(out)?, data.len() as u32]);
            out.write_all(&data)?;
        }

        let lit = |index: usize| layers.facts[index].lit_px as u32;
        let mut table = named("LAYERDEF", table_bytes - NAMED_BYTES);
        table.u32(count);
        for (index, &[address, length]) in (0..count).zip(&places) {
            let moves = settings.moves_of_layer(index);
            let [first, second] = moves.lift;
            table.u32(address);
            table.u32(length);
            table.f32(first.height_mm + second.height_mm);
            table.f32(first.speed_mm_s);
            table.f32(settings.exposure_of_layer_s(index));
            table.f32(settings.layer_mm);
            table.u32(lit(index as usize));
            table.u32(0);
        }
        out.seek(SeekFrom::Start(at.layer_table.into()))?;
        out.write_all(&table.0)?;
        if version >= 518 {
            let rows = places
                .iter()
                .enumerate()
                .map(|(index, &[address, length])| [address, length, lit(index)]);
            out.seek(SeekFrom::Start(at.sub_layers.into()))?;
            out.write_all(&tables::sub_layers(rows))?;
        }
        out.seek(SeekFrom::Start(0))?;
        out.write_all(&tables::file_mark(version, &at))?;
        Ok(true)
    }
}

/// Where `out` stands, as the format addresses it.
fn position(out: &mut dyn WriteSeek) -> io::Result<u32> {
    u32::try_from(out.stream_position()?).map_err(|_| io::ErrorKind::FileTooLarge.into())
}

/// The header with its name and length.
fn header(version: u32, job: &Job<'_>, anti_aliasing: u32) -> Vec<u8> {
    let settings = job.settings;
    let screen = &settings.screen;
    let normal = &settings.normal;
    let [width_px, height_px] = screen.pixels;
    let pixel_um = (screen.size_mm[0] / f64::from(width_px))
        .max(screen.size_mm[1] / f64::from(height_px))
        * 1000.0;
    // A value in the header stands for all layers it names; the flag says that some layer
    // differs and states its own in the layer table. Before 516 the header has no bottom
    // lift.
    let per_layer = (0..job.layers.facts.len() as u32).any(|index| {
        let usual_s = if index < settings.bottom_layers {
            settings.bottom_exposure_s
        } else {
            settings.exposure_s
        };
        settings.exposure_of_layer_s(index) != usual_s
            || (version < 516 && settings.moves_of_layer(index).lift[0] != normal.lift[0])
    });
    let length = tables::header_length(version);
    let mut table = named("HEADER", length);
    table.f32(pixel_um);
    table.f32(settings.layer_mm);
    table.f32(settings.exposure_s);
    table.f32(normal.rest_before_exposure_s);
    table.f32(settings.bottom_exposure_s);
    table.f32(f64::from(settings.bottom_layers));
    table.f32(normal.lift[0].height_mm + normal.lift[1].height_mm);
    table.f32(normal.lift[0].speed_mm_s);
    table.f32(normal.down_speed_mm_s[0]);
    table.f32(job.resin_ml);
    table.u32(anti_aliasing);
    table.u32(width_px);
    table.u32(height_px);
    table.f32(job.resin_ml * settings.density_g_ml);
    table.f32(0.0);
    table.text("$", 4);
    table.u32(per_layer.into());
    table.u32(job.time_s.round() as u32);
    table.u32(settings.transition_layers);
    // The kind of fade from the bottom exposure: the straight one.
    table.u32(0);
    if version >= 516 {
        // The advanced mode. Without it the source reads the header's movement for bottom and
        // normal layers alike and passes over the extra table, so bottom layers would lose
        // their own. The source states the mode only with a second stage.
        table.u32(1);
    }
    if version >= 517 {
        // The grey and blur levels, and the type of resin, which the source leaves at 0.
        table.u16(0);
        table.u16(0);
        table.u32(0);
    }
    if version >= 518 {
        // No exposure times of the printer's own choosing.
        table.u32(0);
    }
    table.0
}

/// The extra table: both stages of the bottom and of the normal movement.
fn extra(settings: &PrintSettings) -> Vec<u8> {
    // The source states a length of 24 for this table, whatever it holds.
    let mut table = named("EXTRA", 24);
    for moves in [&settings.bottom, &settings.normal] {
        table.u32(2);
        for stage in moves.stages() {
            table.f32(stage.height_mm);
            table.f32(stage.up_mm_s);
            table.f32(stage.down_mm_s);
        }
    }
    table.0
}

/// The newest version the printer of files with this `ending` reads.
fn newest_version(ending: &str) -> u32 {
    match ending {
        "pws" | "pw0" | "pwx" => 1,
        "pwmx" | "pwmo" | "pwms" | "pmsq" | "dlp" | "pwma" | "pm3" | "pm3m" => 516,
        "pwmb" | "dl2p" | "pmx2" | "pm3r" | "pm3n" | "pm5" | "px6s" => 517,
        _ => 518,
    }
}

/// An opened file: where each layer lies and how it is coded.
pub(super) struct AnycubicFile {
    file: BufReader<File>,
    /// Address and length of each layer's data.
    places: Vec<[u32; 2]>,
    /// The pictures of lit and dark a layer is made of; none for a layer in greys.
    planes: Option<u8>,
    pixels: u32,
}

impl AnycubicFile {
    /// The runs of layer `index`, counted from 0; `None` when the file does not hold it.
    pub(super) fn layer(&mut self, index: u32) -> Option<Vec<Run>> {
        let &[address, length] = self.places.get(index as usize)?;
        let mut data = vec![0; length as usize];
        self.file.seek(SeekFrom::Start(address.into())).ok()?;
        self.file.read_exact(&mut data).ok()?;
        match self.planes {
            Some(planes) => planes::decode(&data, planes, self.pixels),
            None => code::decode(&data),
        }
    }
}

/// Why a table could not be read.
enum Broken {
    /// The content is not that of such a file.
    Content,
    Io(io::Error),
}

impl From<io::Error> for Broken {
    fn from(error: io::Error) -> Broken {
        match error.kind() {
            io::ErrorKind::UnexpectedEof => Broken::Content,
            _ => Broken::Io(error),
        }
    }
}

/// Opens `file`, whose name is `name`: its settings, its number of layers and what reads them. The
/// name's ending tells how the layers are coded, as the file has no other word on it in all
/// versions.
pub(super) fn open(
    file: BufReader<File>,
    name: &str,
) -> Result<(PrintSettings, u32, AnycubicFile), PrintError> {
    read(file, name).map_err(|broken| match broken {
        Broken::Content => PrintError::NotAPrintFile {
            file: name.to_owned(),
        },
        Broken::Io(error) => PrintError::io(Path::new(name), &error),
    })
}

/// The `length` bytes at `address`.
fn bytes_at(file: &mut BufReader<File>, address: u32, length: usize) -> Result<Vec<u8>, Broken> {
    let mut bytes = vec![0; length];
    file.seek(SeekFrom::Start(address.into()))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The values of the table `name` at `address`: its length and `count` bytes behind it.
fn table_at(
    file: &mut BufReader<File>,
    address: u32,
    name: &str,
    count: usize,
) -> Result<(u32, Vec<u8>), Broken> {
    let mut bytes = bytes_at(file, address, NAMED_BYTES as usize + count)?;
    let values = bytes.split_off(NAMED_BYTES as usize);
    if field_text(&bytes[..12]) != name {
        return Err(Broken::Content);
    }
    Ok((word(&bytes, 3), values))
}

fn read(
    mut file: BufReader<File>,
    name: &str,
) -> Result<(PrintSettings, u32, AnycubicFile), Broken> {
    let size = file.seek(SeekFrom::End(0))?;
    // The mark as far as version 1 has it, which holds every address read here.
    let mark = bytes_at(&mut file, 0, 48)?;
    let version = word(&mark, 3);
    if !mark.starts_with(tables::MAGIC) || !VERSIONS.contains(&version) {
        return Err(Broken::Content);
    }
    let [header_at, layers_at, extra_at] = [word(&mark, 5), word(&mark, 9), word(&mark, 10)];
    let machine_at = match version {
        516.. => word(&mark, 11),
        _ => 0,
    };

    // The header as far as version 1 has it, then the advanced mode of later ones.
    let (length, mut head) = table_at(&mut file, header_at, "HEADER", 80)?;
    if length >= 84 {
        head = bytes_at(&mut file, header_at.saturating_add(NAMED_BYTES), 84)?;
    } else if length < 80 {
        return Err(Broken::Content);
    }
    let advanced = length >= 84 && word(&head, 20) != 0;
    let pixels = [word(&head, 11), word(&head, 12)];
    let area = pixels[0].checked_mul(pixels[1]).ok_or(Broken::Content)?;
    if area == 0 {
        return Err(Broken::Content);
    }

    let (_, counted) = table_at(&mut file, layers_at, "LAYERDEF", 4)?;
    let count = word(&counted, 0);
    let rows_bytes = u64::from(count) * u64::from(LAYER_ROW_BYTES);
    if rows_bytes > size {
        return Err(Broken::Content);
    }
    let mut rows = vec![0; rows_bytes as usize];
    file.read_exact(&mut rows)?;
    let places: Vec<[u32; 2]> = rows
        .as_chunks::<{ LAYER_ROW_BYTES as usize }>()
        .0
        .iter()
        .map(|row| [word(row, 0), word(row, 1)])
        .collect();
    let past_end = |&[address, length]: &[u32; 2]| u64::from(address) + u64::from(length) > size;
    if places.iter().any(past_end) {
        return Err(Broken::Content);
    }

    let machine = match machine_at {
        0 => None,
        address => Some(table_at(&mut file, address, "MACHINE", 96 + 16 + 20)?.1),
    };
    // The display's width, depth and the machine's height follow the two names and two words.
    let stated = |index| machine.as_ref().map_or(0.0, |values| number(values, index));
    let pixel_um = number(&head, 0);
    let size_mm = [0, 1].map(|side| match stated(30 + side) {
        stated_mm if stated_mm > 0.0 => stated_mm,
        _ => pixel_um * f64::from(pixels[side]) / 1000.0,
    });

    // One stage with the header's values, for the normal layers and for all without the
    // advanced mode.
    let rest_s = number(&head, 3);
    let header_moves = moves_of(
        // The one way down is the first used, which stands with the second stage.
        [
            [number(&head, 6), number(&head, 7), 0.0],
            [0.0, 0.0, number(&head, 8)],
        ],
        rest_s,
    );
    let (mut bottom, mut normal) = (header_moves, header_moves);
    if advanced && extra_at != 0 {
        let (_, values) = table_at(&mut file, extra_at, "EXTRA", tables::EXTRA_VALUES * 4)?;
        let block = |first: usize| {
            let stage = |at| [0, 1, 2].map(|i| number(&values, at + i));
            moves_of([stage(first + 1), stage(first + 4)], rest_s)
        };
        (bottom, normal) = (block(0), block(tables::EXTRA_VALUES / 2));
    } else if version < 516 && count > 0 {
        // Before 516 the bottom lift stands only in the layer table.
        bottom.lift[0] = Travel {
            height_mm: number(&rows, 2),
            speed_mm_s: number(&rows, 3),
        };
    }

    let (volume_ml, weight_g) = (number(&head, 9), number(&head, 13));
    let density_g_ml = density(weight_g, volume_ml);
    let ending = ending_of(name);
    let planes = match ending.as_str() {
        "pws" => Some(u8::try_from(word(&head, 10)).map_err(|_| Broken::Content)?),
        _ => None,
    };
    let settings = PrintSettings {
        machine: machine
            .as_ref()
            .map_or_else(String::new, |values| field_text(&values[..96])),
        screen: Screen {
            pixels,
            size_mm,
            // The screens of these printers show the picture flipped.
            mirrored: true,
        },
        build_height_mm: stated(32),
        layer_mm: number(&head, 1),
        exposure_s: number(&head, 2),
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: number(&head, 4),
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: number(&head, 5) as u32,
        transition_layers: word(&head, 18),
        bottom,
        normal,
        edges: Edges {
            // In the pictures of lit and dark the number states how many there are.
            smooth: planes.is_some() || word(&head, 10) > 1,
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
            format: Format::Anycubic { version },
            ending,
        },
    };
    let opened = AnycubicFile {
        file,
        places,
        planes,
        pixels: area,
    };
    Ok((settings, count, opened))
}

/// The movement two stages, each of height, speed up and speed down, and one rest describe. A
/// second stage that climbs nothing is no stage; the whole way down then has the first speed
/// used on it, which stands with the second stage.
fn moves_of(stages: [[f64; 3]; 2], rest_before_exposure_s: f64) -> Moves {
    let [[height, up, down], [second_height, second_up, second_down]] = stages;
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    let (second, down_speed_mm_s) = if second_height > 0.0 {
        (travel(second_height, second_up), [second_down, down])
    } else {
        (travel(0.0, 0.0), [second_down, 0.0])
    };
    Moves {
        lift: [travel(height, up), second],
        down_speed_mm_s,
        rest_before_exposure_s,
        rest_before_lift_s: 0.0,
        rest_after_lift_s: 0.0,
    }
}
