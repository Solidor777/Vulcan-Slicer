// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the strings.

use std::collections::BTreeSet;

use super::*;
use crate::fixtures::strings;

/// Every key is a distinct dotted lower-case name and every string has some text.
#[test]
fn text_keys_are_distinct_dotted_names() {
    let mut seen = BTreeSet::new();
    for text in Text::ALL {
        let key = text.key();
        let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        let parts: Vec<&str> = key.split('.').collect();
        assert!(parts.len() > 1, "{key}");
        assert!(
            parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(allowed)),
            "{key}"
        );
        assert!(seen.insert(key), "{key}");
        assert!(!text.english().is_empty(), "{key}");
    }
}

/// A template is read once: a value that holds braces is kept, and a placeholder with no value
/// stays.
#[test]
fn format_fills_named_placeholders_once() {
    let filled = fill("{a} {b}", |name| (name == "a").then(|| "{b}".to_owned()));
    assert_eq!(filled, "{b} {b}");
    let shown = strings().format(Text::FieldItems, &[("count", "3")]);
    assert_eq!(shown, "3 items");
}
