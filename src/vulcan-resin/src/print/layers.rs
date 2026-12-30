// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Packing layers as they are drawn, and putting the print file together from them.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use vulcan_io::write_beside;

use super::form::{Form, Job, form_of};
use super::narrow::narrowed_to;
use super::{FileKind, Picture, PrintError, PrintSettings};
use crate::estimate::{print_time_s, resin_ml};
use crate::raster::{LayerRuns, Screen};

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
    /// The layer as the print file takes it.
    code: Vec<u8>,
    facts: LayerFacts,
}

/// Packs layer `index`, counted from 0, for a print file of the kind `file`. This is the costly
/// part of writing a layer and needs no file, so it runs on the worker that drew the layer.
pub fn pack(index: u32, runs: &LayerRuns, screen: &Screen, file: &FileKind) -> PackedLayer {
    let pixel_mm2 = (screen.size_mm[0] / f64::from(screen.pixels[0]))
        * (screen.size_mm[1] / f64::from(screen.pixels[1]));
    PackedLayer {
        code: form_of(file).code(index, runs),
        facts: LayerFacts {
            lit_px: runs.lit_px(),
            area_mm2: runs.area_px() * pixel_mm2,
        },
    }
}

/// A file of finished layers on disk, one code after another.
pub struct LayerFile {
    path: PathBuf,
    out: BufWriter<File>,
    facts: Vec<LayerFacts>,
    ends: Vec<u64>,
}

impl LayerFile {
    /// Starts an empty file of layers at `path`.
    pub fn create(path: &Path) -> Result<LayerFile, PrintError> {
        let file = File::create(path).map_err(|error| PrintError::io(path, &error))?;
        Ok(LayerFile {
            path: path.to_owned(),
            out: BufWriter::new(file),
            facts: Vec::new(),
            ends: Vec::new(),
        })
    }

    /// Appends the next layer; layers come in order from the bottom.
    pub fn add(&mut self, layer: PackedLayer) -> Result<(), PrintError> {
        self.out
            .write_all(&layer.code)
            .map_err(|error| PrintError::io(&self.path, &error))?;
        let start = self.ends.last().copied().unwrap_or(0);
        self.ends.push(start + layer.code.len() as u64);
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
            ends: self.ends,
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
    /// Where each layer's code ends in the file, bytes from its start.
    pub ends: Vec<u64>,
}

impl Layers {
    /// The code of each layer, from the bottom up, read from the file as it is asked for.
    pub(super) fn codes(&self) -> io::Result<impl Iterator<Item = io::Result<Vec<u8>>> + '_> {
        let mut file = BufReader::new(File::open(&self.path)?);
        let mut start = 0;
        Ok(self.ends.iter().map(move |&end| {
            let mut code = vec![0; (end - start) as usize];
            start = end;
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
    let narrowed = narrowed_to(settings, form.holds());
    let bytes = layers.ends.last().copied().unwrap_or(0);
    if form.most_bytes().is_some_and(|most| bytes > most) {
        return Err(PrintError::TooLarge);
    }
    let count = layers.facts.len() as u32;
    let name = to.file_stem().unwrap_or_default().to_string_lossy();
    let job = Job {
        name: &name,
        settings: &narrowed.settings,
        layers,
        pictures,
        time_s: print_time_s(&narrowed.settings, count),
        resin_ml: resin_ml(&layers.facts, settings.layer_mm),
    };
    let failed = |error: io::Error| PrintError::io(to, &error);
    write_beside(to, failed, |out| match form.write(out, &job, step) {
        Ok(true) => Ok(()),
        Ok(false) => Err(PrintError::Stopped),
        Err(error) => Err(failed(error)),
    })
}
