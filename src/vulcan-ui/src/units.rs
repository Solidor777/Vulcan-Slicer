// SPDX-License-Identifier: GPL-3.0-only
//! Display units: millimetres, degrees and percent.
//!
//! A project stores lengths in millimetres, angles in radians and factors as plain numbers. The
//! interface shows them in millimetres, degrees and percent, and converts back what a person types.

use egui::emath::round_to_decimals;
use vulcan_graph::Unit;

#[cfg(test)]
mod tests;

/// The number of decimal places a value is shown with: about a hundredth of a millimetre, of a
/// degree or of a percent.
pub(crate) const DECIMALS: usize = 2;

/// How many shown units one stored unit of `unit` makes.
fn shown_per_stored(unit: Unit) -> f64 {
    match unit {
        Unit::Millimetre => 1.0,
        Unit::Radian => 180.0 / std::f64::consts::PI,
        Unit::Dimensionless => 100.0,
    }
}

/// The stored `value` in the display unit: a length in millimetres as it is, an angle in radians
/// as degrees, and a factor as a percentage.
pub(crate) fn to_display(unit: Unit, value: f64) -> f64 {
    value * shown_per_stored(unit)
}

/// The displayed `value` in the stored unit.
pub(crate) fn from_display(unit: Unit, value: f64) -> f64 {
    value / shown_per_stored(unit)
}

/// The symbol shown after a value of `unit`.
pub(crate) fn suffix(unit: Unit) -> &'static str {
    match unit {
        Unit::Millimetre => "mm",
        Unit::Radian => "°",
        Unit::Dimensionless => "%",
    }
}

/// The stored `value` of `unit` as the interface shows it: converted to the display unit, with
/// its decimals, then a space and the suffix.
pub(crate) fn display_number(unit: Unit, value: f64) -> String {
    // Adding zero takes the sign off a value that rounds to nothing.
    let shown = round_to_decimals(to_display(unit, value), DECIMALS) + 0.0;
    format!("{shown:.*} {}", DECIMALS, suffix(unit))
}
