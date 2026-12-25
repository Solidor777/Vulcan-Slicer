// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for sets of faces.

use super::*;

#[test]
fn a_set_of_faces_follows_its_faces() {
    let set = FaceSet::of([2, 3, 9].into_iter());
    let from = [Some(9), None, Some(4), Some(2), Some(3), Some(8)];
    assert_eq!(set.carried(&from), FaceSet::of([0, 3, 4].into_iter()));
}
