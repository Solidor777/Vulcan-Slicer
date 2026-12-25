// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Packing layers as they are drawn, and putting the print file together from them.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Cursor, Seek, Write};
use std::path::{Path, PathBuf};

use vulcan_io::write_beside;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{Picture, PrintError, PrintSettings, code, scene, settings};
use crate::raster::{LayerRuns, Screen};

/// What one layer cures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerFacts {
    /// Pixels lit at any grey.
    pub lit_px: u64,
    /// The lit area, a grey pixel counting as its share, square millimetres.
    pub area_mm2: f64,
}

/// One layer coded and deflated, ready to go into a [`LayerFile`].
pub struct PackedLayer {
    /// A ZIP of the one entry, so that the entry can be moved without deflating it again.
    zip: Vec<u8>,
    facts: LayerFacts,
}

/// Packs layer `index`, counted from 0. This is the costly part of writing a layer and needs no
/// file, so it runs on the worker that drew the layer.
pub fn pack(index: u32, runs: &LayerRuns, screen: &Screen) -> PackedLayer {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let zip = entry(&mut zip, &layer_name(index), &code::encode(runs))
        .and_then(|()| zip.finish())
        .expect("a ZIP is written to memory")
        .into_inner();
    let pixel_mm2 = (screen.size_mm[0] / f64::from(screen.pixels[0]))
        * (screen.size_mm[1] / f64::from(screen.pixels[1]));
    PackedLayer {
        zip,
        facts: LayerFacts {
            lit_px: runs.lit_px(),
            area_mm2: runs.area_px() * pixel_mm2,
        },
    }
}

/// A ZIP of finished layers on disk.
pub struct LayerFile {
    path: PathBuf,
    zip: ZipWriter<BufWriter<File>>,
    facts: Vec<LayerFacts>,
}

impl LayerFile {
    /// Starts an empty file of layers at `path`.
    pub fn create(path: &Path) -> Result<LayerFile, PrintError> {
        let file = File::create(path).map_err(|error| PrintError::io(path, &error))?;
        Ok(LayerFile {
            path: path.to_owned(),
            zip: ZipWriter::new(BufWriter::new(file)),
            facts: Vec::new(),
        })
    }

    /// Appends the next layer; layers come in order from the bottom.
    pub fn add(&mut self, layer: PackedLayer) -> Result<(), PrintError> {
        ZipArchive::new(Cursor::new(layer.zip))
            .and_then(|mut one| self.zip.raw_copy_file(one.by_index_raw(0)?))
            .map_err(|error| PrintError::zip(&self.path, error))?;
        self.facts.push(layer.facts);
        Ok(())
    }

    /// Closes the file.
    pub fn finish(self) -> Result<Layers, PrintError> {
        let path = self.path;
        let mut out = self
            .zip
            .finish()
            .map_err(|error| PrintError::zip(&path, error))?;
        out.flush().map_err(|error| PrintError::io(&path, &error))?;
        Ok(Layers {
            path,
            facts: self.facts,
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
}

/// Writes the print file `to`. It is written beside the target and then renamed to it, so on a
/// failure or a stop the target is as it was.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub fn write_pp1m(
    to: &Path,
    settings: &PrintSettings,
    layers: &Layers,
    previews: &[Picture; 2],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), PrintError> {
    let source = |error| PrintError::zip(&layers.path, error);
    let file = File::open(&layers.path).map_err(|error| PrintError::io(&layers.path, &error))?;
    let mut packed = ZipArchive::new(BufReader::new(file)).map_err(source)?;
    let failed = |error: io::Error| PrintError::io(to, &error);
    let target = |error| PrintError::zip(to, error);
    let count = layers.facts.len() as u32;

    write_beside(to, failed, |out| {
        let mut zip = ZipWriter::new(out);
        for (index, picture) in previews.iter().enumerate() {
            let png = code::png_of(picture.size, png::ColorType::Rgba, &picture.rgba);
            let name = format!("preview_images/preview_{index}.png");
            entry(&mut zip, &name, &png).map_err(target)?;
        }
        let ahead = [
            (settings::SOFTWARE, settings::software_info()),
            (
                settings::LAYERS,
                settings::layers_controller(settings, count),
            ),
            (settings::MACHINE, settings::machine(settings)),
        ];
        for (name, bytes) in &ahead {
            entry(&mut zip, name, bytes).map_err(target)?;
        }
        for index in 0..count {
            if !step(index as f32 / count as f32) {
                return Err(PrintError::Stopped);
            }
            let layer = packed.by_name(&layer_name(index)).map_err(source)?;
            zip.raw_copy_file(layer).map_err(target)?;
        }
        // These entries state what the layers add up to; a reader looks an entry up by name,
        // not by place.
        let behind = [
            (
                "print_info.json",
                settings::print_info(settings, &layers.facts),
            ),
            ("scene.slice", scene::scene_slice(settings, &layers.facts)),
            (
                "calc_layer_volumes.data",
                scene::layer_volumes(settings, &layers.facts),
            ),
        ];
        for (name, bytes) in &behind {
            entry(&mut zip, name, bytes).map_err(target)?;
        }
        zip.finish().map_err(target)?;
        Ok(())
    })
}

/// The entry a layer is in, counted from 0.
pub(super) fn layer_name(index: u32) -> String {
    format!("layer_images/layer_{index}.pw0Img")
}

fn entry(
    zip: &mut ZipWriter<impl Write + Seek>,
    name: &str,
    bytes: &[u8],
) -> zip::result::ZipResult<()> {
    // Deflated, as in known files: a run-length layer still shrinks to a fiftieth.
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file(name, options)?;
    zip.write_all(bytes)?;
    Ok(())
}
