// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Tests for the axis-aligned box.

use glam::DVec3;

use super::*;

#[test]
fn a_union_bounds_both_boxes() {
    let low = Box3 {
        min: DVec3::ZERO,
        max: DVec3::ONE,
    };
    let high = Box3 {
        min: DVec3::splat(2.0),
        max: DVec3::splat(3.0),
    };
    assert_eq!(
        low.union(high),
        Box3 {
            min: DVec3::ZERO,
            max: DVec3::splat(3.0),
        }
    );
}
