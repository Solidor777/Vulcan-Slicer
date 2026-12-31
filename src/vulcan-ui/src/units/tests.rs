// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the display units.

use super::*;

/// Lengths show as millimetres, angles as degrees and factors as percentages, and a typed number
/// converts back to the stored unit.
#[test]
fn values_convert_between_display_and_stored_units() {
    let half_turn = std::f64::consts::PI;
    assert_eq!(display_number(Unit::Millimetre, 12.5), "12.50 mm");
    assert_eq!(display_number(Unit::Radian, half_turn), "180.00 °");
    assert_eq!(display_number(Unit::Dimensionless, 1.5), "150.00 %");
    assert_eq!(display_number(Unit::MoneyPerLitre, 40.0), "40.00");
    assert!((from_display(Unit::Radian, 180.0) - half_turn).abs() < 1e-12);
    assert!((from_display(Unit::Dimensionless, 10.0) - 0.1).abs() < 1e-12);
}
