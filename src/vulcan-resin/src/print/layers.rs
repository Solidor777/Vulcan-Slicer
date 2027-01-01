// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Packing layers as they are drawn, and putting the print file together from them.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use vulcan_io::write_beside;

use super::form::{Form, Job, form_of};
use super::narrow::narrowed_to;
use super::{Exposures, FileKind, Picture, PrintError, PrintSettings, TimesWay};
use crate::estimate::{print_time_s, resin_ml};
use crate::raster::{LayerRuns, Screen, dimmed};

/// What one layer cures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerFacts {
    /// Pixels lit at any grey.
    pub lit_px: u64,
    /// The lit area, a grey pixel counting as its share, square millimetres.
    pub area_mm2: f64,
}

/// One layer coded, ready to go into a [`LayerFile`].
pub struct PackedLayer {
    /// Each picture as the print file takes it, with the `time` of its [`Row`].
    codes: Vec<(u8, Vec<u8>)>,
    facts: LayerFacts,
}

/// Packs one layer for a print file of the kind `file`: its `whole` picture, which its facts
/// count, and the `later` ones, [`Exposures::later_pictures`] of them or none. This is the costly
/// part of writing a layer and needs no file, so it runs on the worker that drew the layer.
///
/// With greys the one picture is shaded by the later ones. A layer lit again has a row for each
/// later picture that is not empty. A layer with a second picture has its row whenever the print
/// has a second time, blank where the picture is empty.
pub fn pack(
    whole: &LayerRuns,
    later: &[LayerRuns],
    exposures: &Exposures,
    screen: &Screen,
    file: &FileKind,
) -> PackedLayer {
    let pixel_mm2 = (screen.size_mm[0] / f64::from(screen.pixels[0]))
        * (screen.size_mm[1] / f64::from(screen.pixels[1]));
    let form = form_of(file);
    // Below the first layer that tells parts apart, a layer is coded as it is drawn.
    let darker = (!exposures.shades.is_empty() && !later.is_empty())
        .then(|| dimmed(whole, later, &exposures.shades, form.holds().least_grey));
    let mut codes = vec![(0, form.code(darker.as_ref().unwrap_or(whole)))];
    match exposures.way {
        TimesWay::One | TimesWay::Grey => {}
        TimesWay::Again => {
            for (time, picture) in (1..).zip(later) {
                if picture.lit_px() > 0 {
                    codes.push((time, form.code(picture)));
                }
            }
        }
        TimesWay::Second => {
            if !exposures.added_s.is_empty() {
                let blank = || LayerRuns::from_runs(whole.width(), whole.height(), []);
                let code = match later.first() {
                    Some(picture) => form.code(picture),
                    None => form.code(&blank()),
                };
                codes.push((1, code));
            }
        }
    }
    PackedLayer {
        codes,
        facts: LayerFacts {
            lit_px: whole.lit_px(),
            area_mm2: whole.area_px() * pixel_mm2,
        },
    }
}

/// One picture in a [`LayerFile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// The layer the picture belongs to, counted from 0.
    pub layer: u32,
    /// Which of the layer's pictures it is: 0 for the first, `k` for the one lit for
    /// `added_s[k - 1]`.
    pub time: u8,
    /// Where its code ends in the file, bytes from the file's start.
    pub end: u64,
}

/// A file of finished layers on disk, one code after another.
pub struct LayerFile {
    path: PathBuf,
    out: BufWriter<File>,
    facts: Vec<LayerFacts>,
    rows: Vec<Row>,
}

impl LayerFile {
    /// Starts an empty file of layers at `path`.
    pub fn create(path: &Path) -> Result<LayerFile, PrintError> {
        let file = File::create(path).map_err(|error| PrintError::io(path, &error))?;
        Ok(LayerFile {
            path: path.to_owned(),
            out: BufWriter::new(file),
            facts: Vec::new(),
            rows: Vec::new(),
        })
    }

    /// Appends the next layer; layers come in order from the bottom.
    pub fn add(&mut self, layer: PackedLayer) -> Result<(), PrintError> {
        let index = self.facts.len() as u32;
        for (time, code) in layer.codes {
            self.out
                .write_all(&code)
                .map_err(|error| PrintError::io(&self.path, &error))?;
            let start = self.rows.last().map_or(0, |row| row.end);
            self.rows.push(Row {
                layer: index,
                time,
                end: start + code.len() as u64,
            });
        }
        self.facts.push(layer.facts);
        Ok(())
    }

    /// Closes the file.
    pub fn finish(mut self) -> Result<Layers, PrintError> {
        self.out
            .flush()
            .map_err(|error| PrintError::io(&self.path, &error))?;
        Ok(Layers {
            path: self.path,
            facts: self.facts,
            rows: self.rows,
        })
    }
}

/// The finished layers of a plate.
#[derive(Debug, Clone, PartialEq)]
pub struct Layers {
    /// The file that holds them.
    pub path: PathBuf,
    /// What each layer cures, from the bottom up.
    pub facts: Vec<LayerFacts>,
    /// The pictures in the file, layer by layer from the bottom, each layer's in the order they
    /// are lit.
    pub rows: Vec<Row>,
}

impl Layers {
    /// The code of each row, read from the file as it is asked for.
    pub(super) fn codes(&self) -> io::Result<impl Iterator<Item = io::Result<Vec<u8>>> + '_> {
        let mut file = BufReader::new(File::open(&self.path)?);
        let mut start = 0;
        Ok(self.rows.iter().map(move |row| {
            let mut code = vec![0; (row.end - start) as usize];
            start = row.end;
            file.read_exact(&mut code)?;
            Ok(code)
        }))
    }
}

/// Writes the print file `to` in the form `settings` name, with a picture for each of
/// [`picture_sizes`](super::picture_sizes). What the form does not hold is narrowed as
/// [`narrowed`](super::narrowed) tells. The file is written beside the target and then renamed
/// to it, so on a failure or a stop the target is as it was.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub fn write_print(
    to: &Path,
    settings: &PrintSettings,
    layers: &Layers,
    pictures: &[Picture],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), PrintError> {
    let form = form_of(&settings.file);
    write_as(&*form, to, settings, layers, pictures, step)
}

/// [`write_print`] with the writer `form`.
pub(super) fn write_as(
    form: &dyn Form,
    to: &Path,
    settings: &PrintSettings,
    layers: &Layers,
    pictures: &[Picture],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), PrintError> {
    let mut narrowed = narrowed_to(settings, form.holds());
    // Where less time is drawn darker, the layers hold greys like those of smooth edges, and every
    // form states them so.
    narrowed.settings.edges.smooth |= !settings.exposures.shades.is_empty();
    let bytes = layers.rows.last().map_or(0, |row| row.end);
    if form.most_bytes().is_some_and(|most| bytes > most) {
        return Err(PrintError::TooLarge);
    }
    let name = to.file_stem().unwrap_or_default().to_string_lossy();
    let job = Job {
        name: &name,
        settings: &narrowed.settings,
        layers,
        pictures,
        time_s: print_time_s(&narrowed.settings, &layers.rows),
        resin_ml: resin_ml(&layers.facts, settings.layer_mm),
    };
    let failed = |error: io::Error| PrintError::io(to, &error);
    write_beside(to, failed, |out| match form.write(out, &job, step) {
        Ok(true) => Ok(()),
        Ok(false) => Err(PrintError::Stopped),
        Err(error) => Err(failed(error)),
    })
}
