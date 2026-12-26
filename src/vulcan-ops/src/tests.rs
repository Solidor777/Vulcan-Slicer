// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of what all built-in steps share.

use vulcan_graph::{ParamType, Unit, Value};

use super::*;

/// The window shows a number without a unit times 100, as a percentage, so a share is stored
/// as 0 to 1.
#[test]
fn shares_start_between_nothing_and_all() {
    let mut types = StepTypes::new();
    register(&mut types);
    let mut seen = 0;
    for step in types.iter() {
        for def in step.schema().params.defs() {
            if let (
                ParamType::Number {
                    unit: Unit::Dimensionless,
                    ..
                },
                Some(Value::Number { value, .. }),
            ) = (&def.ty, &def.default)
            {
                assert!((0.0..=1.0).contains(value), "{} is {value}", def.name);
                seen += 1;
            }
        }
    }
    assert!(seen > 0);
}
