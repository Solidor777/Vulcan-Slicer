// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the working folders.

use super::*;

/// A folder with unsaved changes is offered once its run is gone, and not while the run holds it.
#[test]
fn a_folder_held_by_a_running_program_is_not_a_crash() {
    let temp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("temp");
    let root = temp.join(format!("vulcan-graph-{}-working", std::process::id()));
    let (first, _) = WorkingFolder::open(&root).unwrap();
    let copy = next_copy(first.path()).unwrap();
    copy.record("Kit", None, true).unwrap();

    let (second, crashed) = WorkingFolder::open(&root).unwrap();
    assert!(crashed.is_empty());

    drop(first);
    let (third, mut crashed) = WorkingFolder::open(&root).unwrap();
    assert_eq!(crashed.len(), 1);
    let run = crashed.remove(0);
    assert_eq!(run.project, "Kit");
    run.discard().unwrap();

    second.close().unwrap();
    third.close().unwrap();
    recycle(&root).unwrap();
}
