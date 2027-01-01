// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
// Translated from UVtools (AGPL-3.0) and PrusaSlicer (AGPL-3.0)
//! The `.sl1` form of PrusaSlicer and the Prusa printers: a ZIP of the job's two settings
//! files, one 8-bit grey PNG for each layer and two preview pictures.
//!
//! The entries, their names and the way a picture lies are those of PrusaSlicer's writer
//! (`ResultExport/SLA/SL1.cpp` and `Format/SL1.cpp`), as that is what the printer reads. The keys
//! are those it and UVtools' `SL1File` read.
//!
//! A picture lies as PrusaSlicer draws it for a screen in portrait: its columns run along the
//! plate's depth and its rows along its width. PrusaSlicer's `Trafo` swaps X and Y, turns the
//! columns over unless `display_mirror_x` is on and the rows over unless `display_mirror_y` is on.
//! The files written here state `display_mirror_x` on, so the columns start at the plate's front.
//! For a mirrored screen `display_mirror_y` is off: the first pixel is the plate's front right
//! corner and the front left corner is the first pixel of the last row. For a screen that is not
//! mirrored it is on, and the first pixel is the front left corner. Either way the picture is the
//! screen's own picture turned by a quarter, so a layer is coded without knowing which it is.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::bytes::ending_of;
use super::form::{Form, Holds, Job, Moving, Resting, WriteSeek};
use super::{
    Exposures, FileKind, Format, Moves, PrintError, PrintSettings, TimesWay, Travel, code,
};
use crate::raster::{Edges, LayerRuns, Run, Screen};

#[cfg(test)]
mod tests;

/// The entry of the values the printer prints with.
pub(super) const CONFIG: &str = "config.ini";

/// The entry of the slicer's settings, which states the screen.
const SLICER: &str = "prusaslicer.ini";

/// The sizes of the two preview pictures.
const PICTURE_SIZES: [[u32; 2]; 2] = [[400, 400], [800, 480]];

/// When the file states it was made: a fixed time, so that the same print gives the same bytes.
const CREATED: &str = "1980-01-01 at 00:00:00 UTC";

/// How many of the layers the printer counts as faded are not transition layers: the first has the
/// full bottom exposure and the last the normal one.
///
/// Source: `Project._fill_layers_times` of Prusa's printer program sla-fw.
const FADE_ENDS: u32 = 2;

/// The writer of the form. The printer moves and rests by itself, and it fades from the first
/// layer on.
pub(super) struct Sl1;

impl Form for Sl1 {
    fn holds(&self) -> Holds {
        Holds {
            moving: Moving::Nothing,
            second_stage: false,
            resting: Resting::Nothing,
            fades_from_first: true,
            least_grey: 1,
            transitions: true,
            whole_numbers: false,
            light_power: false,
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

    /// The layer's PNG, turned to portrait.
    fn code(&self, runs: &LayerRuns) -> Vec<u8> {
        // Row i of the picture is the screen's column i, read from the screen's last row.
        grey_png(&turned(runs, true, false))
    }

    fn write(
        &self,
        out: &mut dyn WriteSeek,
        job: &Job<'_>,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> io::Result<bool> {
        let count = job.layers.facts.len() as u32;
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        // A PNG is deflated already.
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut zip = ZipWriter::new(out);
        entry(&mut zip, CONFIG, deflated, config(job, count).as_bytes())?;
        entry(&mut zip, SLICER, deflated, slicer(job.settings).as_bytes())?;
        for (index, png) in (0..count).zip(job.layers.codes()?) {
            if !step(index as f32 / count as f32) {
                return Ok(false);
            }
            let name = format!("{}{index:05}.png", job.name);
            entry(&mut zip, &name, stored, &png?)?;
        }
        for picture in job.pictures {
            let [width, height] = picture.size;
            let png = code::png_of(picture.size, png::ColorType::Rgba, &picture.rgba);
            let name = format!("thumbnail/thumbnail{width}x{height}.png");
            entry(&mut zip, &name, stored, &png)?;
        }
        zip.finish()?;
        Ok(true)
    }
}

fn entry(
    zip: &mut ZipWriter<impl Write + Seek>,
    name: &str,
    options: SimpleFileOptions,
    bytes: &[u8],
) -> io::Result<()> {
    zip.start_file(name, options)?;
    zip.write_all(bytes)
}

/// Lines of `key = value`, as both settings files have them.
fn ini(values: &[(&str, String)]) -> String {
    values
        .iter()
        .map(|(key, value)| format!("{key} = {value}\n"))
        .collect()
}

/// The model code of the Prusa printer with this screen. The printer refuses a file that states
/// any other, so the name of the machine profile has no place here.
fn model(screen: &Screen) -> &'static str {
    if screen.pixels == [2560, 1620] {
        "SL1S"
    } else {
        "SL1"
    }
}

/// The values the printer prints with: the exposures, the layers that fade from the bottom
/// exposure to the normal one and what the print takes.
fn config(job: &Job<'_>, layers: u32) -> String {
    let settings = job.settings;
    ini(&[
        ("action", "print".to_owned()),
        ("expTime", settings.exposure_s.to_string()),
        ("expTimeFirst", settings.bottom_exposure_s.to_string()),
        // The code of the fast tilt.
        ("expUserProfile", "0".to_owned()),
        ("fileCreationTimestamp", CREATED.to_owned()),
        ("hollow", "0".to_owned()),
        ("jobDir", job.name.to_owned()),
        ("layerHeight", settings.layer_mm.to_string()),
        ("materialName", settings.resin.clone()),
        (
            "numFade",
            (settings.transition_layers + FADE_ENDS).to_string(),
        ),
        ("numFast", layers.to_string()),
        ("numSlow", "0".to_owned()),
        ("printTime", job.time_s.to_string()),
        ("printerModel", model(&settings.screen).to_owned()),
        ("printerVariant", "default".to_owned()),
        (
            "prusaSlicerVersion",
            concat!("Vulcan Slicer ", env!("CARGO_PKG_VERSION")).to_owned(),
        ),
        ("usedMaterial", job.resin_ml.to_string()),
    ])
}

/// The settings of the slicer that tell the screen, the machine and the resin.
fn slicer(settings: &PrintSettings) -> String {
    let screen = &settings.screen;
    let [width_px, height_px] = screen.pixels;
    let [width_mm, height_mm] = screen.size_mm;
    let flag = |on: bool| u8::from(on).to_string();
    ini(&[
        ("display_height", height_mm.to_string()),
        ("display_mirror_x", flag(true)),
        ("display_mirror_y", flag(!screen.mirrored)),
        ("display_orientation", "portrait".to_owned()),
        ("display_pixels_x", width_px.to_string()),
        ("display_pixels_y", height_px.to_string()),
        ("display_width", width_mm.to_string()),
        ("exposure_time", settings.exposure_s.to_string()),
        (
            "faded_layers",
            (settings.transition_layers + FADE_ENDS).to_string(),
        ),
        ("gamma_correction", flag(settings.edges.smooth)),
        (
            "initial_exposure_time",
            settings.bottom_exposure_s.to_string(),
        ),
        ("initial_layer_height", settings.layer_mm.to_string()),
        ("layer_height", settings.layer_mm.to_string()),
        ("material_density", settings.density_g_ml.to_string()),
        ("material_type", settings.resin_type.clone()),
        ("material_vendor", settings.resin_maker.clone()),
        ("max_print_height", settings.build_height_mm.to_string()),
        ("printer_model", model(screen).to_owned()),
        ("printer_settings_id", settings.machine.clone()),
        ("printer_technology", "SLA".to_owned()),
        ("printer_variant", "default".to_owned()),
        ("sla_material_settings_id", settings.resin.clone()),
    ])
}

/// `layer` with its columns as rows: row `i` of the result is column `i` of `layer`, or the
/// column `i` from its end with `columns_reversed`, read down the rows of `layer`, or up them with
/// `rows_reversed`. It works on where a row differs from the one before, so it costs as much as
/// the outlines are long, not as the screen is large.
fn turned(layer: &LayerRuns, rows_reversed: bool, columns_reversed: bool) -> LayerRuns {
    let (width, height) = (layer.width(), layer.height());
    // Each row as its stretches, every one as its end and its grey.
    let mut stretches: Vec<(u32, u8)> = Vec::new();
    let mut starts = vec![0_usize];
    let mut x = 0;
    for run in layer.runs() {
        let mut left = run.length;
        while left > 0 {
            let taken = left.min(width - x);
            x += taken;
            left -= taken;
            stretches.push((x, run.grey));
            if x == width {
                starts.push(stretches.len());
                x = 0;
            }
        }
    }
    let row = |index: u32| {
        let index = if rows_reversed {
            height - 1 - index
        } else {
            index
        } as usize;
        &stretches[starts[index]..starts[index + 1]]
    };

    let mut columns: Vec<Vec<Run>> = vec![Vec::new(); width as usize];
    // The row of each column at which the grey it has now began.
    let mut since = vec![0_u32; width as usize];
    let mut close = |columns_from: u32, to: u32, at: u32, grey: u8| {
        for column in columns_from as usize..to as usize {
            let length = at - since[column];
            if length > 0 {
                columns[column].push(Run { length, grey });
                since[column] = at;
            }
        }
    };
    for index in 1..height {
        let (mut before, mut here) = (row(index - 1).iter(), row(index).iter());
        let (mut old, mut new) = (before.next(), here.next());
        let mut from = 0;
        while let (Some(&(old_end, old_grey)), Some(&(new_end, new_grey))) = (old, new) {
            let to = old_end.min(new_end);
            if old_grey != new_grey {
                close(from, to, index, old_grey);
            }
            if old_end == to {
                old = before.next();
            }
            if new_end == to {
                new = here.next();
            }
            from = to;
        }
    }
    let mut from = 0;
    for &(to, grey) in row(height - 1) {
        close(from, to, height, grey);
        from = to;
    }

    if columns_reversed {
        columns.reverse();
    }
    LayerRuns::from_runs(height, width, columns.into_iter().flatten())
}

/// `layer` as an 8-bit grey PNG picture of its size.
fn grey_png(layer: &LayerRuns) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, layer.width(), layer.height());
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    // A layer is flat areas, which the fast level shrinks well.
    encoder.set_compression(png::Compression::Fast);
    encoder
        .write_header()
        .and_then(|mut writer| {
            let mut picture = writer.stream_writer()?;
            let mut same = [0; 4096];
            for run in layer.runs() {
                same.fill(run.grey);
                let mut left = run.length as usize;
                while left > 0 {
                    let taken = left.min(same.len());
                    picture.write_all(&same[..taken])?;
                    left -= taken;
                }
            }
            picture.finish()
        })
        .expect("a picture of a screen with all its dots is written to memory");
    bytes
}

/// The runs of the 8-bit grey PNG picture `bytes` of `size` dots; `None` when it is no such
/// picture.
fn grey_runs(bytes: &[u8], size: [u32; 2]) -> Option<LayerRuns> {
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().ok()?;
    let info = reader.info();
    let fits = [info.width, info.height] == size
        && info.color_type == png::ColorType::Grayscale
        && info.bit_depth == png::BitDepth::Eight
        && !info.interlaced;
    if !fits {
        return None;
    }
    let mut runs: Vec<Run> = Vec::new();
    for _ in 0..size[1] {
        let row = reader.next_row().ok()??;
        for dots in row.data().chunk_by(|one, next| one == next) {
            let length = dots.len() as u32;
            match runs.last_mut() {
                Some(last) if last.grey == dots[0] => last.length += length,
                _ => runs.push(Run {
                    length,
                    grey: dots[0],
                }),
            }
        }
    }
    Some(LayerRuns::from_runs(size[0], size[1], runs))
}

/// An opened file: its archive, the entries of its layers and how their pictures lie.
pub(super) struct Sl1File {
    zip: ZipArchive<BufReader<File>>,
    layers: Vec<String>,
    /// The screen's pixels along the plate's width and depth.
    pixels: [u32; 2],
    portrait: bool,
    mirror_x: bool,
    mirror_y: bool,
}

impl Sl1File {
    /// The runs of layer `index`, counted from 0, as the screen holds them; `None` when the file
    /// does not hold it.
    pub(super) fn layer(&mut self, index: u32) -> Option<Vec<Run>> {
        let name = self.layers.get(index as usize)?;
        let mut png = Vec::new();
        self.zip.by_name(name).ok()?.read_to_end(&mut png).ok()?;
        let [width, height] = self.pixels;
        let layer = if self.portrait {
            let picture = grey_runs(&png, [height, width])?;
            turned(&picture, !self.mirror_x, self.mirror_x)
        } else {
            let picture = grey_runs(&png, [width, height])?;
            if self.mirror_y {
                // Turned by a half: two swaps of rows and columns, the second from the ends.
                turned(&turned(&picture, false, false), true, true)
            } else {
                picture
            }
        };
        Some(layer.runs().collect())
    }
}

/// The values of the entry `name`, a file of `key = value` lines.
fn values(
    zip: &mut ZipArchive<BufReader<File>>,
    name: &str,
    file: &str,
) -> Result<HashMap<String, String>, PrintError> {
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => not_a_print_file(file),
        _ => PrintError::io(Path::new(file), &error),
    };
    let mut text = String::new();
    zip.by_name(name)
        .map_err(|_| not_a_print_file(file))?
        .read_to_string(&mut text)
        .map_err(failed)?;
    Ok(text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect())
}

fn not_a_print_file(file: &str) -> PrintError {
    PrintError::NotAPrintFile {
        file: file.to_owned(),
    }
}

/// Opens `zip`, the file named `name`: its settings, its number of layers and what reads them.
pub(super) fn open(
    mut zip: ZipArchive<BufReader<File>>,
    name: &str,
) -> Result<(PrintSettings, u32, Sl1File), PrintError> {
    let config = values(&mut zip, CONFIG, name)?;
    let slicer = values(&mut zip, SLICER, name)?;
    let text =
        |values: &HashMap<String, String>, key: &str| values.get(key).cloned().unwrap_or_default();
    let number = |values: &HashMap<String, String>, key: &str| {
        values
            .get(key)
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or_default()
    };
    let pixel_count = |key: &str| slicer.get(key).and_then(|value| value.parse::<u32>().ok());
    let pixels = match (
        pixel_count("display_pixels_x"),
        pixel_count("display_pixels_y"),
    ) {
        (Some(width), Some(height)) if width.checked_mul(height).is_some_and(|area| area > 0) => {
            [width, height]
        }
        _ => return Err(not_a_print_file(name)),
    };
    // The layers are the pictures beside the settings files; their numbers give their order.
    let mut layers: Vec<String> = zip
        .file_names()
        .filter_map(Result::ok)
        .map(|entry| entry.into_owned())
        .filter(|entry| entry.ends_with(".png") && !entry.contains('/'))
        .collect();
    layers.sort();
    let count = layers.len() as u32;

    let flag = |key: &str| number(&slicer, key) != 0.0;
    let (mirror_x, mirror_y) = (flag("display_mirror_x"), flag("display_mirror_y"));
    let still = Travel {
        height_mm: 0.0,
        speed_mm_s: 0.0,
    };
    let moves = Moves {
        lift: [still; 2],
        down_speed_mm_s: [0.0; 2],
        rest_before_exposure_s: 0.0,
        rest_before_lift_s: 0.0,
        rest_after_lift_s: 0.0,
    };
    let ending = ending_of(name);
    let settings = PrintSettings {
        machine: text(&slicer, "printer_settings_id"),
        screen: Screen {
            pixels,
            size_mm: [
                number(&slicer, "display_width"),
                number(&slicer, "display_height"),
            ],
            mirrored: mirror_x != mirror_y,
        },
        build_height_mm: number(&slicer, "max_print_height"),
        layer_mm: number(&config, "layerHeight"),
        exposure_s: number(&config, "expTime"),
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: number(&config, "expTimeFirst"),
        light_power: 1.0,
        bottom_light_power: 1.0,
        // The printer lights the first layer alone at the full bottom exposure.
        bottom_layers: 1,
        transition_layers: (number(&config, "numFade") as u32).saturating_sub(FADE_ENDS),
        bottom: moves,
        normal: moves,
        edges: Edges {
            smooth: slicer
                .get("gamma_correction")
                .is_none_or(|_| flag("gamma_correction")),
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: text(&slicer, "sla_material_settings_id"),
        resin_maker: text(&slicer, "material_vendor"),
        resin_type: text(&slicer, "material_type"),
        film: String::new(),
        density_g_ml: number(&slicer, "material_density"),
        vat_celsius: 0.0,
        file: FileKind {
            format: Format::Sl1,
            ending,
        },
    };
    let opened = Sl1File {
        zip,
        layers,
        pixels,
        portrait: text(&slicer, "display_orientation") != "landscape",
        mirror_x,
        mirror_y,
    };
    Ok((settings, count, opened))
}
