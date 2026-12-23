// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the name tag.

use crate::{NAME_TAG, is_tagged};

#[test]
fn the_macro_puts_the_tag_in_front_of_a_name() {
    assert_eq!(
        crate::tagged!("solver.step"),
        format!("{NAME_TAG}solver.step")
    );
}

#[test]
fn only_a_name_that_starts_with_the_tag_is_tagged() {
    assert!(is_tagged(crate::tagged!("draw")));
    assert!(is_tagged(NAME_TAG));
    assert!(!is_tagged("draw"));
    assert!(!is_tagged(""));
    assert!(!is_tagged(&NAME_TAG[1..]));
    assert!(!is_tagged(&format!("x{NAME_TAG}draw")));
}
