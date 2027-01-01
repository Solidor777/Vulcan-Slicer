// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Reading a print file back: its settings at once, each layer when asked.

use std::cmp::Reverse;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek};
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde_json::Value;
use zip::ZipArchive;
use zip::result::ZipError;

use super::anycubic::{self, AnycubicFile};
use super::bytes::shortest;
use super::ctb::{self, CtbFile};
use super::cxdlp::{self, CxdlpFile};
use super::cxdlpv4::{self, CxdlpV4File};
use super::goo::{self, GooFile};
use super::pwsz::{layer_name, support_name};
use super::settings::{LAYERS, MACHINE, PLAIN_ANTI_COUNT};
use super::sl1::{self, Sl1File};
use super::{
    Exposures, FileKind, Format, Moves, PrintError, PrintSettings, TimesWay, Travel, code,
    file_name,
};
use crate::raster::{Edges, LayerRuns, Screen};

/// A print file with its settings read and its layers still in it. It reads the files of this
/// program and of others that write the same forms.
///
/// What a file does not hold reads back as 0, as an empty text or, for the smoothing of edges,
/// as on. A PWSZ file has no place for these of the [`PrintSettings`]: the faintest grey, the
/// blur, the smoothing between layers, and the speeds of a second stage that is not there. Its
/// screen reads as mirrored. The other forms lack more: the maker and the type of the resin, the
/// film and the temperature, and an older Anycubic file the name of the resin too. A `.cxdlp` file
/// states no height of the machine and no density, and its screen reads as not mirrored. A
/// `.cxdlpv4` file states no name of the resin.
pub struct PrintFile {
    path: PathBuf,
    open: Open,
    settings: PrintSettings,
    layers: u32,
}

/// The rows of a file that may light one height several times, gathered into layers: rows that
/// follow each other at one height are one layer.
pub(super) struct Heights {
    /// How long each row is lit, seconds.
    lit_s: Vec<f64>,
    /// The number of the first row of each layer.
    firsts: Vec<u32>,
}

impl Heights {
    /// Gathers rows, each as its height, coded as the file codes it, and its seconds.
    pub(super) fn of(rows: impl IntoIterator<Item = (u32, f64)>) -> Heights {
        let (mut lit_s, mut firsts) = (Vec::new(), Vec::new());
        let mut last = None;
        for (number, (height, seconds)) in (0..).zip(rows) {
            if last != Some(height) {
                firsts.push(number);
                last = Some(height);
            }
            lit_s.push(seconds);
        }
        Heights { lit_s, firsts }
    }

    /// How many layers the rows make.
    pub(super) fn count(&self) -> u32 {
        self.firsts.len() as u32
    }

    /// The numbers of the rows of layer `index`; `None` when there is no such layer.
    fn rows(&self, index: u32) -> Option<Range<u32>> {
        let first = *self.firsts.get(index as usize)?;
        let end = self.firsts.get(index as usize + 1).copied();
        Some(first..end.unwrap_or(self.lit_s.len() as u32))
    }

    /// The added times of the layer with the most rows.
    pub(super) fn exposures(&self) -> Exposures {
        let most = (0..self.count())
            .filter_map(|index| self.rows(index))
            .min_by_key(|rows| Reverse(rows.len()));
        let added_s: Vec<f64> = most
            .into_iter()
            .flat_map(|rows| rows.skip(1))
            .map(|row| self.lit_s[row as usize])
            .collect();
        let way = if added_s.is_empty() {
            TimesWay::One
        } else {
            TimesWay::Again
        };
        Exposures {
            way,
            added_s,
            shades: Vec::new(),
        }
    }
}

/// A file as its layers are read from it, by its form.
enum Open {
    Pwsz(ZipArchive<BufReader<File>>),
    Anycubic(AnycubicFile),
    Ctb(CtbFile),
    Cxdlp(CxdlpFile),
    CxdlpV4(CxdlpV4File),
    Goo(GooFile),
    Sl1(Sl1File),
}

impl PrintFile {
    /// Opens the print file at `path`. Its first bytes tell its form, never its ending.
    pub fn open(path: &Path) -> Result<PrintFile, PrintError> {
        let failed = |error: io::Error| match error.kind() {
            io::ErrorKind::UnexpectedEof => not_a_print_file(path),
            _ => PrintError::io(path, &error),
        };
        let mut file = File::open(path).map_err(failed)?;
        let mut first = [0; 8];
        file.read_exact(&mut first).map_err(failed)?;
        file.rewind().map_err(failed)?;
        let opened = |(settings, layers, open)| PrintFile {
            path: path.to_owned(),
            open,
            settings,
            layers,
        };
        let name = file_name(path);
        if first.starts_with(b"PK") {
            open_zip(path, file)
        } else if first == *b"ANYCUBIC" {
            let (settings, layers, file) = anycubic::open(BufReader::new(file), &name)?;
            Ok(opened((settings, layers, Open::Anycubic(file))))
        } else if first.starts_with(&ctb::MAGIC.to_le_bytes()) {
            let (settings, layers, file) = ctb::open(BufReader::new(file), &name)?;
            Ok(opened((settings, layers, Open::Ctb(file))))
        } else if first == *cxdlp::FAMILY {
            // Both of Creality's forms open alike and state their version behind the mark.
            let mut head = [0; cxdlp::MAGIC.len() + 2];
            file.read_exact(&mut head).map_err(failed)?;
            file.rewind().map_err(failed)?;
            if head.ends_with(&cxdlpv4::VERSION.to_be_bytes()) {
                let (settings, layers, file) = cxdlpv4::open(BufReader::new(file), &name)?;
                Ok(opened((settings, layers, Open::CxdlpV4(file))))
            } else {
                let (settings, layers, file) = cxdlp::open(BufReader::new(file), &name)?;
                Ok(opened((settings, layers, Open::Cxdlp(file))))
            }
        } else if first.starts_with(b"V3.0") {
            let (settings, layers, file) = goo::open(BufReader::new(file), &name)?;
            Ok(opened((settings, layers, Open::Goo(file))))
        } else {
            Err(not_a_print_file(path))
        }
    }

    /// What the file states.
    pub fn settings(&self) -> &PrintSettings {
        &self.settings
    }

    /// How many layers it holds.
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// The exposures of layer `index`, counted from 0, in the order they are lit: each as its
    /// seconds and its picture.
    pub fn exposures(&mut self, index: u32) -> Result<Vec<(f64, LayerRuns)>, PrintError> {
        let mut exposures = self
            .pictures_of(index)?
            .into_iter()
            .map(|(seconds, number)| Ok((seconds, self.picture(number)?)))
            .collect::<Result<Vec<_>, PrintError>>()?;
        // The printer lights a second picture only in the layers of the normal exposure.
        if self.settings.exposures.way == TimesWay::Second
            && index >= self.settings.first_full_layer()
            && let Open::Pwsz(zip) = &mut self.open
        {
            for &added_s in &self.settings.exposures.added_s {
                let coded = read(zip, &self.path, &support_name(index))?;
                let runs = code::decode(&coded).ok_or_else(|| not_a_print_file(&self.path))?;
                let [width, height] = self.settings.screen.pixels;
                exposures.push((added_s, LayerRuns::from_runs(width, height, runs)));
            }
        }
        Ok(exposures)
    }

    /// The pixels of layer `index`, counted from 0. Where a height is lit several times, each pixel
    /// is the brightest that its pictures have.
    pub fn layer(&mut self, index: u32) -> Result<LayerRuns, PrintError> {
        let mut pictures = self.pictures_of(index)?.into_iter();
        let Some((_, first)) = pictures.next() else {
            return Err(not_a_print_file(&self.path));
        };
        pictures.try_fold(self.picture(first)?, |whole, (_, number)| {
            Ok(whole.brightest(&self.picture(number)?))
        })
    }

    /// The pictures that the layer list of the file has for layer `index`, in the order they are
    /// lit: each as its seconds and its number in the file.
    fn pictures_of(&self, index: u32) -> Result<Vec<(f64, u32)>, PrintError> {
        let heights = match &self.open {
            Open::Ctb(file) => &file.heights,
            Open::Goo(file) => &file.heights,
            Open::CxdlpV4(file) => &file.heights,
            Open::Pwsz(_) | Open::Anycubic(_) | Open::Cxdlp(_) | Open::Sl1(_) => {
                return Ok(vec![(self.settings.exposure_of_layer_s(index), index)]);
            }
        };
        let rows = heights
            .rows(index)
            .ok_or_else(|| not_a_print_file(&self.path))?;
        Ok(rows.map(|row| (heights.lit_s[row as usize], row)).collect())
    }

    /// The picture `number` of the file: a row of the forms that have rows, else the layer.
    fn picture(&mut self, number: u32) -> Result<LayerRuns, PrintError> {
        let runs = match &mut self.open {
            Open::Pwsz(zip) => code::decode(&read(zip, &self.path, &layer_name(number))?),
            Open::Anycubic(file) => file.layer(number),
            Open::Ctb(file) => file.row(number),
            Open::Cxdlp(file) => file.layer(number),
            Open::CxdlpV4(file) => file.row(number),
            Open::Goo(file) => file.row(number),
            Open::Sl1(file) => file.layer(number),
        };
        let runs = runs.ok_or_else(|| not_a_print_file(&self.path))?;
        let [width, height] = self.settings.screen.pixels;
        Ok(LayerRuns::from_runs(width, height, runs))
    }
}

/// Opens the ZIP `file` as a print file of the form that the names of its entries tell.
fn open_zip(path: &Path, file: File) -> Result<PrintFile, PrintError> {
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|error| broken(path, error))?;
    if zip.index_for_name(sl1::CONFIG).is_some() {
        let (settings, layers, file) = sl1::open(zip, &file_name(path))?;
        return Ok(PrintFile {
            path: path.to_owned(),
            open: Open::Sl1(file),
            settings,
            layers,
        });
    }
    if zip.index_for_name(MACHINE).is_none() {
        return Err(not_a_print_file(path));
    }
    let machine = json(&mut zip, path, MACHINE)?;
    let layers = json(&mut zip, path, LAYERS)?;
    let (Some(layers), Some(settings)) = (whole(&layers["count"]), settings_of(&machine)) else {
        return Err(not_a_print_file(path));
    };
    let mut opened = PrintFile {
        path: path.to_owned(),
        open: Open::Pwsz(zip),
        settings,
        layers,
    };
    // Other programs state the count of a file without smoothing in smoothed files too, so the
    // greys of a layer decide.
    if !opened.settings.edges.smooth && layers > 0 {
        let middle = opened.layer(layers / 2)?;
        opened.settings.edges.smooth = middle.runs().any(|run| !matches!(run.grey, 0 | 255));
    }
    Ok(opened)
}

/// The settings the machine entry states. `None` where the screen or the resin is missing.
fn settings_of(machine: &Value) -> Option<PrintSettings> {
    let kind = &machine["machine_type"];
    let active = &machine["machine_extern"]["active_resins"][0];
    let resins = machine["machine_extern"]["user_resins"].as_array()?;
    let resin = resins
        .iter()
        .find(|resin| &resin["property"]["name"] == active)
        .or_else(|| resins.first())?;
    let (property, slice) = (&resin["property"], &resin["slicepara"]);
    let stages = &resin["slice_extpara"]["multi_state_paras"];
    let moves = |block: &str, prefix: &str, off: &str| {
        moves_of(
            [&stages[format!("{block}_0")], &stages[format!("{block}_1")]],
            [
                number(&slice[off]),
                number(&slice[format!("{prefix}wait_before_lift")]),
                number(&slice[format!("{prefix}wait_after_lift")]),
            ],
        )
    };
    Some(PrintSettings {
        machine: string(&kind["name"]),
        screen: Screen {
            pixels: [whole(&kind["res_x"])?, whole(&kind["res_y"])?],
            size_mm: [number(&kind["print_xsize"]), number(&kind["print_ysize"])],
            // The screens of this family show the picture flipped.
            mirrored: true,
        },
        build_height_mm: number(&kind["print_zsize"]),
        layer_mm: number(&slice["zthick"]),
        exposure_s: number(&slice["exposure_time"]),
        exposures: exposures_of(&resin["slice_extpara"]),
        support_exposure_s: None,
        bottom_exposure_s: number(&slice["bott_time"]),
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: whole(&slice["bott_layers"]).unwrap_or_default(),
        transition_layers: whole(&resin["slice_extpara"]["transition_layercount"])
            .unwrap_or_default(),
        bottom: moves("bott", "bott_", "bott_off_time"),
        normal: moves("normal", "", "off_time"),
        edges: Edges {
            smooth: whole(&slice["anti_count"]).is_none_or(|count| count > PLAIN_ANTI_COUNT),
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: string(&property["name"]),
        resin_maker: string(&property["brand_name"]),
        resin_type: string(&property["type"]),
        film: string(&property["film_name"]),
        density_g_ml: number(&property["density"]),
        vat_celsius: number(&property["target_temperature"]),
        file: FileKind {
            format: Format::Pwsz,
            ending: string(&kind["key_suffix"]),
        },
    })
}

/// The second time the resin states, where its mark has the printer light second pictures.
fn exposures_of(stated: &Value) -> Exposures {
    if stated["separate_support_img_enabled"] != true {
        return Exposures::default();
    }
    Exposures {
        way: TimesWay::Second,
        added_s: vec![number(&stated["separate_support_exposure_delayed"])],
        shades: Vec::new(),
    }
}

/// The movement two stages and three rests describe.
fn moves_of(stages: [&Value; 2], rests: [f64; 3]) -> Moves {
    let [first, second] = stages;
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    let up = travel(number(&first["height"]), number(&first["up_speed"]));
    let down = number(&first["down_speed"]);
    let second_height = number(&second["height"]);
    // A second stage that climbs nothing is no stage, and its speeds are only filling.
    let (lift, down_speed_mm_s) = if second_height > 0.0 {
        (
            [up, travel(second_height, number(&second["up_speed"]))],
            [number(&second["down_speed"]), down],
        )
    } else {
        ([up, travel(0.0, 0.0)], [down, 0.0])
    };
    Moves {
        lift,
        down_speed_mm_s,
        rest_before_exposure_s: rests[0],
        rest_before_lift_s: rests[1],
        rest_after_lift_s: rests[2],
    }
}

fn number(value: &Value) -> f64 {
    let wide = value.as_f64().unwrap_or_default();
    // The file holds 32-bit numbers.
    shortest(wide as f32)
}

fn whole(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|whole| u32::try_from(whole).ok())
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The bytes of the entry `name`.
fn read(
    zip: &mut ZipArchive<BufReader<File>>,
    path: &Path,
    name: &str,
) -> Result<Vec<u8>, PrintError> {
    let mut bytes = Vec::new();
    zip.by_name(name)
        .map_err(|error| broken(path, error))?
        .read_to_end(&mut bytes)
        .map_err(|error| PrintError::io(path, &error))?;
    Ok(bytes)
}

fn json(
    zip: &mut ZipArchive<BufReader<File>>,
    path: &Path,
    name: &str,
) -> Result<Value, PrintError> {
    let bytes = read(zip, path, name)?;
    serde_json::from_slice(&bytes).map_err(|_| not_a_print_file(path))
}

/// The error of an archive that does not read as a print file.
fn broken(path: &Path, error: ZipError) -> PrintError {
    match error {
        ZipError::Io(error) => PrintError::io(path, &error),
        _ => not_a_print_file(path),
    }
}

fn not_a_print_file(path: &Path) -> PrintError {
    PrintError::NotAPrintFile {
        file: file_name(path),
    }
}
