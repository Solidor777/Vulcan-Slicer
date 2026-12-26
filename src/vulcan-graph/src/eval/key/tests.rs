// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the keys results are stored under.

use super::*;
use crate::{Item, ParamName, ParamValues};

/// The hash of one value as a step's key takes it in.
fn hashed(value: &Value) -> Key {
    let mut hasher = blake3::Hasher::new();
    add_value(&mut hasher, Some(value));
    hasher.finalize()
}

#[test]
fn an_items_value_changes_the_key() {
    let list = |spacing| {
        let name = ParamName::new("spacing").unwrap();
        Value::Items(vec![Item {
            number: 1,
            kind: ParamName::new("islands").unwrap(),
            on: true,
            values: ParamValues::from([(name, Value::mm(spacing))]),
        }])
    };

    assert_eq!(hashed(&list(4.0)), hashed(&list(4.0)));
    assert_ne!(hashed(&list(4.0)), hashed(&list(5.0)));
}
