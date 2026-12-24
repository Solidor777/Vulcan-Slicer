// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::thread;

use super::recycle;

#[test]
fn folders_recycled_from_short_lived_threads_are_gone() {
    let root = std::env::temp_dir().join(format!("vulcan-io-recycle-{}", std::process::id()));
    let folders: Vec<_> = (0..16).map(|n| root.join(n.to_string())).collect();
    for folder in &folders {
        fs::create_dir_all(folder).unwrap();
    }
    thread::scope(|scope| {
        for folder in &folders {
            scope.spawn(move || recycle(folder).unwrap());
        }
    });
    assert!(folders.iter().all(|folder| !folder.exists()));
    recycle(&root).unwrap();
}
