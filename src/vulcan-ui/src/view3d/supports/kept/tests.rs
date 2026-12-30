// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::Arc;

use glam::DAffine3;
use vulcan_support::{Base, Braces, Maker, Raft, SupportSet};

use super::Kept;

#[test]
fn the_supports_are_searched_again_only_when_they_or_the_choice_change() {
    let set = Arc::new(SupportSet {
        base: Base {
            lift_mm: 5.0,
            raft: Raft::None,
            braces: Braces::None,
            on_model: false,
        },
        passes: 1,
        types: Vec::new(),
        groups: Vec::new(),
        tips: Vec::new(),
        trees: Vec::new(),
        braces: Vec::new(),
        fins: Vec::new(),
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
        fin_ends: Vec::new(),
    });
    let other = Arc::new(SupportSet::clone(&set));
    let mut kept = Kept::default();
    let frame = DAffine3::IDENTITY;
    let maker = Maker::Rule { pass: 0, rule: 1 };

    let chosen = Arc::clone(&kept.chosen(&set, frame, &[], &[]).marked);
    let made = kept.made_by(&set, maker);

    assert!(Arc::ptr_eq(
        &chosen,
        &kept.chosen(&set, frame, &[], &[]).marked
    ));
    assert!(Arc::ptr_eq(&made, &kept.made_by(&set, maker)));
    assert!(!Arc::ptr_eq(
        &chosen,
        &kept.chosen(&other, frame, &[], &[]).marked
    ));
    assert!(!Arc::ptr_eq(&made, &kept.made_by(&other, maker)));
}
