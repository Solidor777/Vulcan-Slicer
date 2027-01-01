// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
// Copyright (c) 2020-2026 PTRTECH
//! The form of the Anycubic PWSZ family (`.pp1m`, `.pp1`, `.pm4u`, `.pm7`, `.pm7m` and
//! `.pwsz`): a ZIP of two preview pictures, one image per layer and the settings. The endings of
//! the family are translated from UVtools (AGPL-3.0), `AnycubicZipFile.cs`, which writes all of
//! them with the same keys, pictures and layer images; a file states its own ending.
//!
//! A print with a second time has a second folder of pictures, one per layer, which the printer
//! lights after the layer's own picture.

use std::io::{self, Cursor, Seek, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::form::{Form, Holds, Job, Moving, Resting, WriteSeek};
use super::{TimesWay, code, scene, settings};
use crate::raster::LayerRuns;

#[cfg(test)]
pub(super) mod tests;

/// The sizes of the two preview pictures of every ending of the family, smallest first.
pub(super) const PICTURE_SIZES: [[u32; 2]; 2] = [[224, 168], [336, 252]];

/// The writer of the form. It holds every setting.
pub(super) struct Pwsz;

impl Form for Pwsz {
    fn holds(&self) -> Holds {
        Holds {
            moving: Moving::Full,
            second_stage: true,
            resting: Resting::Each,
            fades_from_first: false,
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
        &[TimesWay::One, TimesWay::Second, TimesWay::Grey]
    }

    /// A ZIP of the picture's one entry, so that the entry can be moved into the file without
    /// deflating it again. Its name is given as it is moved.
    fn code(&self, runs: &LayerRuns) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        entry(&mut zip, "layer", &code::encode(runs))
            .and_then(|()| zip.finish())
            .expect("a ZIP is written to memory")
            .into_inner()
    }

    fn nearest_grey(&self, grey: u8) -> u8 {
        code::nearest_grey(grey)
    }

    fn write(
        &self,
        out: &mut dyn WriteSeek,
        job: &Job<'_>,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> io::Result<bool> {
        let (settings, layers) = (job.settings, job.layers);
        let count = layers.facts.len() as u32;
        let mut zip = ZipWriter::new(out);
        for (index, picture) in job.pictures.iter().enumerate() {
            let png = code::png_of(picture.size, png::ColorType::Rgba, &picture.rgba);
            let name = format!("preview_images/preview_{index}.png");
            entry(&mut zip, &name, &png)?;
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
            entry(&mut zip, name, bytes)?;
        }
        for (row, packed) in layers.rows.iter().zip(layers.codes()?) {
            let index = row.layer;
            if !step(index as f32 / count as f32) {
                return Ok(false);
            }
            let mut packed = ZipArchive::new(Cursor::new(packed?))?;
            let name = match row.time {
                0 => layer_name(index),
                _ => support_name(index),
            };
            zip.raw_copy_file_rename(packed.by_index_raw(0)?, name)?;
        }
        // These entries state what the layers add up to; a reader looks an entry up by name,
        // not by place.
        let behind = [
            (
                "print_info.json",
                settings::print_info(job.time_s, job.resin_ml),
            ),
            ("scene.slice", scene::scene_slice(settings, &layers.facts)),
            (
                "calc_layer_volumes.data",
                scene::layer_volumes(settings, &layers.facts),
            ),
        ];
        for (name, bytes) in &behind {
            entry(&mut zip, name, bytes)?;
        }
        zip.finish()?;
        Ok(true)
    }
}

/// The entry a layer is in, counted from 0.
pub(super) fn layer_name(index: u32) -> String {
    format!("layer_images/layer_{index}.pw0Img")
}

/// The entry the second picture of a layer is in, counted from 0.
pub(super) fn support_name(index: u32) -> String {
    format!("support_images/layer_{index}.pw0Img")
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
