// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::sync::Barrier;
use std::thread;

use super::write_beside;
use crate::recycle;

#[test]
fn two_writes_to_one_target_at_the_same_time_do_not_mix() {
    let folder = std::env::temp_dir().join(format!("vulcan-io-twice-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let target = folder.join("kit.vulcan");
    // Both writes are half done when either goes on.
    let half_way = Barrier::new(2);
    thread::scope(|scope| {
        for byte in *b"ab" {
            let (target, half_way) = (&target, &half_way);
            scope.spawn(move || {
                write_beside(
                    target,
                    |error| error,
                    |out| -> io::Result<()> {
                        out.write_all(&[byte; 100_000])?;
                        half_way.wait();
                        out.write_all(&[byte; 100_000])
                    },
                )
                .unwrap();
            });
        }
    });
    let content = fs::read(&target).unwrap();
    let files = fs::read_dir(&folder).unwrap().count();
    recycle(&folder).unwrap();
    assert_eq!(content.len(), 200_000);
    assert!(content.iter().all(|&byte| byte == content[0]));
    assert_eq!(files, 1);
}

#[test]
fn a_write_removes_the_part_files_of_programs_that_no_longer_run() {
    let folder = std::env::temp_dir().join(format!("vulcan-io-parts-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    // A program that has run and ended.
    let mut ended = Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    ended.wait().unwrap();
    let left = folder.join(format!("kit.vulcan.{}-0.part", ended.id()));
    let in_use = folder.join(format!("kit.vulcan.{}-999.part", std::process::id()));
    for part in [&left, &in_use] {
        fs::write(part, "half").unwrap();
    }
    write_beside(
        &folder.join("kit.vulcan"),
        |error| error,
        |out| out.write_all(b"whole"),
    )
    .unwrap();
    let remaining = [left.exists(), in_use.exists()];
    recycle(&folder).unwrap();
    assert_eq!(remaining, [false, true]);
}
