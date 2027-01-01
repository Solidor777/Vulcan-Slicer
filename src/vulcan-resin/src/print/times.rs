// SPDX-License-Identifier: AGPL-3.0-only
//! Giving parts of a layer different times: what a form of print file can do and what a print
//! asks for.

/// A way a print file gives parts of one layer different times.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum TimesWay {
    /// Every layer is lit once.
    #[default]
    One,
    /// The plate moves a little and the same height is lit again with another picture.
    Again,
    /// Each layer has a second picture, lit on with the plate at rest.
    Second,
}

/// The exposures a print has besides that of each layer's first picture. The default is none.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Exposures {
    /// How the later pictures are lit.
    pub way: TimesWay,
    /// The time each later picture adds, seconds, one entry per picture in the order they are
    /// lit.
    pub added_s: Vec<f64>,
}
