// SPDX-License-Identifier: GPL-3.0-only
//! Tests for values and units.

use super::*;

/// The 3D point and the rotation name their types.
#[test]
fn point3_and_rotation_have_their_type_names() {
    assert_eq!(Value::Point3(glam::DVec3::ZERO).type_name(), "point3");
    assert_eq!(Value::Rotation(glam::DVec3::ZERO).type_name(), "rotation");
}

/// The number constructors attach the unit their name states.
#[test]
fn constructors_carry_units() {
    assert_eq!(
        Value::mm(12.5),
        Value::Number {
            value: 12.5,
            unit: Unit::Millimetre
        }
    );
    assert_eq!(
        Value::rad(0.5),
        Value::Number {
            value: 0.5,
            unit: Unit::Radian
        }
    );
    assert_eq!(Value::number(2.0).type_name(), "number");
    assert_eq!(Unit::Millimetre.symbol(), "mm");
    assert_eq!(Unit::Dimensionless.symbol(), "");
}
