// SPDX-License-Identifier: AGPL-3.0-only
//! The `.pp1m` print file: a ZIP of two preview pictures, one image per layer and the settings,
//! the form of the Anycubic PWSZ family.

mod code;
mod layers;
mod reader;
mod scene;
mod settings;
#[cfg(test)]
mod tests;

use std::io;
use std::path::Path;

pub use code::layer_png;
pub use layers::{LayerFacts, LayerFile, Layers, PackedLayer, pack, write_pp1m};
pub use reader::PrintFile;

use crate::raster::{Edges, Screen};

/// The sizes of the two preview pictures of a print file, dots across and down, smallest first.
pub const PREVIEW_SIZES: [[u32; 2]; 2] = [[224, 168], [336, 252]];

/// A picture of the plate that a print file shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Dots across and down.
    pub size: [u32; 2],
    /// Red, green, blue and opacity of each dot, row by row from the top.
    pub rgba: Vec<u8>,
}

/// One stage of a plate movement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Travel {
    /// How far the plate moves, millimetres.
    pub height_mm: f64,
    /// How fast it moves, millimetres per second.
    pub speed_mm_s: f64,
}

/// How the plate moves and rests around one exposure. The way down crosses the distances of the
/// lift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moves {
    /// The two stages up, in the order the plate makes them.
    pub lift: [Travel; 2],
    /// The speeds of the way down, millimetres per second, in the order the plate uses them.
    /// Without a second lift distance only the first is used.
    pub down_speed_mm_s: [f64; 2],
    /// Wait before the light goes on, seconds.
    pub rest_before_exposure_s: f64,
    /// Wait after the light goes off, seconds.
    pub rest_before_lift_s: f64,
    /// Wait at the top of the lift, seconds.
    pub rest_after_lift_s: f64,
}

/// One distance the plate crosses up and down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stage {
    pub(crate) height_mm: f64,
    pub(crate) up_mm_s: f64,
    pub(crate) down_mm_s: f64,
}

impl Moves {
    /// The two stages the format states, the one next to the layer first. Without a second lift
    /// distance the first is the whole movement, and the second climbs nothing at the same
    /// speeds, which a firmware estimating time divides by.
    pub(crate) fn stages(&self) -> [Stage; 2] {
        let [lift, second] = self.lift;
        let [first_down, last_down] = self.down_speed_mm_s;
        let stage = |height_mm, up_mm_s, down_mm_s| Stage {
            height_mm,
            up_mm_s,
            down_mm_s,
        };
        if second.height_mm > 0.0 {
            [
                stage(lift.height_mm, lift.speed_mm_s, last_down),
                stage(second.height_mm, second.speed_mm_s, first_down),
            ]
        } else {
            [
                stage(lift.height_mm, lift.speed_mm_s, first_down),
                stage(0.0, lift.speed_mm_s, first_down),
            ]
        }
    }
}

/// Everything a print file states besides its layers and pictures.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintSettings {
    /// The machine's name.
    pub machine: String,
    /// The exposure screen the layers are drawn for.
    pub screen: Screen,
    /// The highest the machine can print, millimetres.
    pub build_height_mm: f64,
    /// Thickness of each layer, millimetres.
    pub layer_mm: f64,
    /// How long a normal layer is lit, seconds.
    pub exposure_s: f64,
    /// How long a bottom layer is lit, seconds.
    pub bottom_exposure_s: f64,
    /// How many first layers get the bottom values.
    pub bottom_layers: u32,
    /// How many layers step from the bottom exposure to the normal one.
    pub transition_layers: u32,
    /// The movement of the bottom layers.
    pub bottom: Moves,
    /// The movement of every other layer.
    pub normal: Moves,
    /// How the edges of the layers are drawn.
    pub edges: Edges,
    /// Whether each layer averages several cuts.
    pub smooth_between_layers: bool,
    /// The resin's name.
    pub resin: String,
    /// Who makes the resin; empty when not filled in.
    pub resin_maker: String,
    /// The type of resin.
    pub resin_type: String,
    /// The film in the vat; empty when not filled in.
    pub film: String,
    /// Weight of one millilitre of resin, grams.
    pub density_g_ml: f64,
    /// The temperature the vat is heated to, degrees Celsius.
    pub vat_celsius: f64,
}

/// Why a print file could not be written or read. The text is one plain sentence for a person.
#[derive(Debug, thiserror::Error)]
pub enum PrintError {
    /// The file's content is not that of a print file.
    #[error("{file} is not a print file.")]
    NotAPrintFile {
        /// The file's name.
        file: String,
    },
    /// The disk has no room left.
    #[error("Could not save: the disk is full.")]
    DiskFull,
    /// Reading or writing failed.
    #[error("{file} could not be used: {reason}.")]
    Io {
        /// The file's name.
        file: String,
        /// What went wrong.
        reason: String,
    },
    /// The caller asked to stop.
    #[error("Stopped.")]
    Stopped,
}

impl PrintError {
    /// The error of a failed file operation on `path`.
    fn io(path: &Path, error: &io::Error) -> PrintError {
        if error.kind() == io::ErrorKind::StorageFull {
            return PrintError::DiskFull;
        }
        PrintError::Io {
            file: file_name(path),
            reason: error.to_string(),
        }
    }

    /// The error of a failed operation on the archive at `path`.
    fn zip(path: &Path, error: zip::result::ZipError) -> PrintError {
        match error {
            zip::result::ZipError::Io(error) => PrintError::io(path, &error),
            other => PrintError::Io {
                file: file_name(path),
                reason: other.to_string(),
            },
        }
    }
}

/// The last part of `path`, as a person knows the file.
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
