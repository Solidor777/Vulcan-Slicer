// SPDX-License-Identifier: AGPL-3.0-only
use std::path::PathBuf;

use super::is_file;

#[test]
fn a_file_of_every_format_opens_the_window() {
    for ending in ["vulcan", "stl", "obj", "ply", "3mf", "AMF", "fbx"] {
        assert!(
            is_file(&PathBuf::from(format!("part.{ending}"))),
            "{ending}"
        );
    }
    assert!(!is_file(&PathBuf::from("serve")));
}
