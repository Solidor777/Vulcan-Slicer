// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! Print files: one description of a print, written in the form a machine reads, and read back.

mod anycubic;
mod bytes;
mod code;
mod ctb;
mod cxdlp;
mod cxdlpv4;
mod form;
mod goo;
mod layers;
mod narrow;
mod pwsz;
mod reader;
mod scene;
mod settings;
mod sl1;
#[cfg(test)]
mod tests;
mod times;

use std::io;
use std::path::Path;

use vulcan_io::{file_name, io_failure};

pub use code::{grey_png, layer_png, picture_png};
pub use layers::{LayerFacts, LayerFile, Layers, PackedLayer, Row, pack, write_print};
pub use narrow::{
    LeftOut, MoveSetting, Narrowed, joined, narrowed, states_movement, without_place,
};
pub use reader::PrintFile;
pub use times::{Exposures, SAME_TIME_S, TimePlan, TimesWay, plan_times};

use crate::raster::{Edges, Screen};

/// The form of a print file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// The ZIP of the Anycubic PWSZ family.
    Pwsz,
    /// The file of tables of the older Anycubic printers.
    Anycubic {
        /// The version of its tables: 1, 516, 517 or 518; 515 is read only.
        version: u32,
    },
    /// The file of printers that Chitubox slices for, version 3.
    Ctb,
    /// The file of the Elegoo printers, `.goo`, and the same as `.prz`.
    Goo,
    /// The ZIP of the Prusa printers, `.sl1` and `.sl1s`.
    Sl1,
    /// The file of Creality's printers, `.cxdlp`, version 3.
    Cxdlp,
    /// The file of Creality's newer printers, `.cxdlpv4`, version 4.
    CxdlpV4 {
        /// Whether layers are coded in pairs of pixels in 8 greys, as the HALOT-X1 reads them.
        pairs: bool,
    },
}

/// What kind of file a machine reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileKind {
    /// The form of the file.
    pub format: Format,
    /// The ending of its name, lower case, without the point.
    pub ending: String,
}

/// The sizes of the pictures a print file of the kind `file` shows, dots across and down.
pub fn picture_sizes(file: &FileKind) -> &'static [[u32; 2]] {
    form::form_of(file).picture_sizes()
}

/// The ways a print file of the kind `file` can give parts of a layer different times.
pub fn ways_of(file: &FileKind) -> &'static [TimesWay] {
    form::form_of(file).ways()
}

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

/// How far the plate lifts before a layer is lit again, millimetres, as
/// `OperationDoubleExposure.cs` of UVtools (AGPL-3.0) sets it.
const AGAIN_LIFT_MM: f64 = 0.1;

impl PrintSettings {
    /// How long the picture of `row` is lit, seconds, and how the plate moves and rests round it.
    /// A layer lit again lifts 0.1 mm in one stage at the speeds next to the layer, keeps the
    /// rests round the lift and does not rest before the light.
    pub(crate) fn of_row(&self, row: Row) -> (f64, Moves) {
        let moves = *self.moves_of_layer(row.layer);
        if row.time == 0 {
            return (self.exposure_of_layer_s(row.layer), moves);
        }
        let [near, _] = moves.stages();
        let lift = |height_mm| Travel {
            height_mm,
            speed_mm_s: near.up_mm_s,
        };
        let again = Moves {
            lift: [lift(AGAIN_LIFT_MM), lift(0.0)],
            down_speed_mm_s: [near.down_mm_s; 2],
            rest_before_exposure_s: 0.0,
            ..moves
        };
        (self.exposures.added_s[usize::from(row.time) - 1], again)
    }
}

/// Everything a print file states besides its layers and pictures.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintSettings {
    /// The machine's name as its print files write it.
    pub machine: String,
    /// The exposure screen the layers are drawn for.
    pub screen: Screen,
    /// The highest the machine can print, millimetres.
    pub build_height_mm: f64,
    /// Thickness of each layer, millimetres.
    pub layer_mm: f64,
    /// How long the first picture of a normal layer is lit, seconds.
    pub exposure_s: f64,
    /// The exposures of the later pictures.
    pub exposures: Exposures,
    /// How long the resin asks for supports to be lit in each normal layer, seconds; none when
    /// it asks for no time of their own.
    pub support_exposure_s: Option<f64>,
    /// How long a bottom layer is lit, seconds.
    pub bottom_exposure_s: f64,
    /// The share of the time the light is on while a layer other than a bottom one is lit, 0 to 1.
    pub light_power: f64,
    /// The same for the bottom layers.
    pub bottom_light_power: f64,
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
    /// The kind of file the machine reads.
    pub file: FileKind,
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
    /// The file is of a version of its form that is not read.
    #[error("{file} is a version {version} print file, which cannot be read.")]
    OtherVersion {
        /// The file's name.
        file: String,
        /// The version it states.
        version: u16,
    },
    /// The file holds its layers scrambled with a key.
    #[error("{file} is encrypted, so it cannot be read.")]
    Encrypted {
        /// The file's name.
        file: String,
    },
    /// The layers are larger than the file's form can address.
    #[error("This file would be larger than its format allows.")]
    TooLarge,
}

impl PrintError {
    /// The error of a failed file operation on `path`.
    fn io(path: &Path, error: &io::Error) -> PrintError {
        match io_failure(path, error) {
            Some((file, reason)) => PrintError::Io { file, reason },
            None => PrintError::DiskFull,
        }
    }
}
