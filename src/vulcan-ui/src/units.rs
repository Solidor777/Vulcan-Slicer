// SPDX-License-Identifier: GPL-3.0-only
//! Display units.
//!
//! A project stores angles in radians and factors as plain numbers. The interface shows them in
//! degrees and percent, and converts back what a person types. It shows every other unit as
//! stored, a price as a bare number.

use egui::emath::round_to_decimals;
use vulcan_graph::Unit;

#[cfg(test)]
mod tests;

/// The number of decimal places a value is shown with: about a hundredth of a millimetre, of a
/// degree or of a percent.
const DECIMALS: usize = 2;

/// How far a number may be from a whole number of thousandths and still count as one: room for a
/// length that was held in single precision.
const NEAR_THOUSANDTH: f64 = 0.02;

/// The number of decimal places of `shown`, a number in its display unit: one more than
/// [`DECIMALS`] where that one is not 0, as in a layer height of 0.025 mm or a position of
/// 1.025 mm. From 1 up, only a whole number of thousandths has it.
fn decimals(shown: f64) -> usize {
    let exact = shown.abs() * 1000.0;
    let thousandths = exact.round();
    let whole = thousandths < 1000.0 || (exact - thousandths).abs() < NEAR_THOUSANDTH;
    if whole && thousandths % 10.0 != 0.0 {
        DECIMALS + 1
    } else {
        DECIMALS
    }
}

/// `shown`, a number in its display unit, rounded to the decimals it is shown with.
pub(crate) fn rounded(shown: f64) -> f64 {
    // Adding zero takes the sign off a value that rounds to nothing.
    round_to_decimals(shown, decimals(shown)) + 0.0
}

/// `shown`, a number in its display unit, as text with its decimals.
pub(crate) fn number(shown: f64) -> String {
    let shown = rounded(shown);
    format!("{shown:.*}", decimals(shown))
}

/// How many shown units one stored unit of `unit` makes.
fn shown_per_stored(unit: Unit) -> f64 {
    match unit {
        Unit::Millimetre
        | Unit::Second
        | Unit::MillimetrePerSecond
        | Unit::Celsius
        | Unit::GramPerMillilitre
        | Unit::Newton
        | Unit::SquareMillimetre
        | Unit::MoneyPerLitre => 1.0,
        Unit::Radian => 180.0 / std::f64::consts::PI,
        Unit::Dimensionless => 100.0,
    }
}

/// The stored `value` in the display unit: an angle in radians as degrees, a factor as a
/// percentage, and a value of any other unit as it is.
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
        Unit::Second => "s",
        Unit::MillimetrePerSecond => "mm/s",
        Unit::Celsius => "°C",
        Unit::GramPerMillilitre => "g/ml",
        Unit::Newton => "N",
        Unit::SquareMillimetre => "mm²",
        Unit::Dimensionless => "%",
        Unit::MoneyPerLitre => "",
    }
}

/// The stored `value` of `unit` as the interface shows it: converted to the display unit, with
/// its decimals, then a space and the suffix where the unit has one.
pub(crate) fn display_number(unit: Unit, value: f64) -> String {
    let number = number(to_display(unit, value));
    match suffix(unit) {
        "" => number,
        suffix => format!("{number} {suffix}"),
    }
}
