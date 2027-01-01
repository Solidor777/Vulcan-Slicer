// SPDX-License-Identifier: AGPL-3.0-only
//! What the writer of each form of print file is: what the form holds, how it codes a layer and
//! how it lays out the file.

use std::io::{self, Seek, Write};

use super::anycubic::Anycubic;
use super::ctb::Ctb;
use super::cxdlp::Cxdlp;
use super::cxdlpv4::CxdlpV4;
use super::goo::Goo;
use super::pwsz::Pwsz;
use super::sl1::Sl1;
use super::{FileKind, Format, Layers, Picture, PrintSettings, TimesWay};
use crate::raster::LayerRuns;

/// What a form holds of the plate's movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Moving {
    /// Bottom and normal layers each have their own lift and return.
    Full,
    /// Bottom layers have their own lift and lift speed, but share the return speed.
    BottomLift,
    /// Nothing: the printer moves by itself.
    Nothing,
}

/// What a form holds of the rests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Resting {
    /// Each rest, for bottom and for normal layers.
    Each,
    /// One pause for bottom layers and one for normal layers.
    OnePause,
    /// One rest before exposure for all layers.
    OneBeforeExposure,
    /// No rest.
    Nothing,
}

/// What a form has room for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Holds {
    pub(super) moving: Moving,
    /// A second stage of lift and return.
    pub(super) second_stage: bool,
    pub(super) resting: Resting,
    /// The printer lights the first layer alone at the full bottom exposure and fades from there,
    /// so the file states no number of bottom layers.
    pub(super) fades_from_first: bool,
    /// The least grey above 0 that a layer holds as lit; 1 when it holds every one.
    pub(super) least_grey: u8,
    /// The file states how many layers step from the bottom exposure to the normal one.
    pub(super) transitions: bool,
    /// The form keeps whole numbers: bottom exposure in seconds, exposure in tenths of a second,
    /// lifts in millimetres, speeds in millimetres per second and the rest before exposure in
    /// seconds, at least 1.
    pub(super) whole_numbers: bool,
    /// The file states the light power of the bottom and of the other layers.
    pub(super) light_power: bool,
}

/// Everything that goes into one print file.
pub(super) struct Job<'a> {
    /// The file's name without its ending.
    pub(super) name: &'a str,
    /// The settings after they are narrowed to what the form holds.
    pub(super) settings: &'a PrintSettings,
    pub(super) layers: &'a Layers,
    pub(super) pictures: &'a [Picture],
    /// About how long the print takes, seconds.
    pub(super) time_s: f64,
    /// The resin the layers cure, millilitres.
    pub(super) resin_ml: f64,
}

/// What a print file is written to.
pub(super) trait WriteSeek: Write + Seek {}

impl<T: Write + Seek> WriteSeek for T {}

/// One form of print file.
pub(super) trait Form {
    /// What the form has room for.
    fn holds(&self) -> Holds;
    /// The sizes of its pictures, dots across and down.
    fn picture_sizes(&self) -> &'static [[u32; 2]];
    /// The largest file the form can address, bytes; none without such a limit.
    fn most_bytes(&self) -> Option<u64>;
    /// The ways the form can give parts of a layer different times.
    fn ways(&self) -> &'static [TimesWay];
    /// One picture of a layer as it goes into the file.
    fn code(&self, runs: &LayerRuns) -> Vec<u8>;
    /// The grey nearest to `grey` that a picture of the file holds as lit.
    fn nearest_grey(&self, grey: u8) -> u8 {
        grey.max(1)
    }
    /// Writes the file. False when `step`, which is given the share done, asks to stop.
    fn write(
        &self,
        out: &mut dyn WriteSeek,
        job: &Job<'_>,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> io::Result<bool>;
}

/// The writer of the form `file` names.
pub(super) fn form_of(file: &FileKind) -> Box<dyn Form> {
    match file.format {
        Format::Pwsz => Box::new(Pwsz),
        Format::Anycubic { version } => Box::new(Anycubic {
            version,
            on_off: file.ending == "pws",
        }),
        Format::Ctb => Box::new(Ctb),
        Format::Cxdlp => Box::new(Cxdlp),
        Format::CxdlpV4 { pairs } => Box::new(CxdlpV4 { pairs }),
        Format::Goo => Box::new(Goo {
            differences: file.ending != "prz",
        }),
        Format::Sl1 => Box::new(Sl1),
    }
}
