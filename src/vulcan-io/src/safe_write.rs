// SPDX-License-Identifier: AGPL-3.0-only
//! Writing a file so that its target is never half written.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::recycle;

#[cfg(test)]
mod tests;

/// Writes a part file beside `path` with `write`, flushes it to the disk and renames it to `path`.
/// When `write` or a file operation fails, `path` is as it was and the part file goes to the
/// recycle bin. `failed` makes the caller's error of a failed file operation.
///
/// Each call has a part file of its own, so of two writes to one target at the same time, the one
/// that ends last wins whole. A program that dies while writing leaves its part file, which the
/// next write of the same target moves to the recycle bin.
pub fn write_beside<E>(
    path: &Path,
    failed: impl Fn(io::Error) -> E,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<(), E> {
    recycle_abandoned(path);
    let part = part_of(path);
    let mut out = BufWriter::new(File::create(&part).map_err(&failed)?);
    let written = write(&mut out).and_then(|()| {
        out.flush()
            .and_then(|()| out.get_ref().sync_all())
            .map_err(&failed)
    });
    drop(out);
    written
        .and_then(|()| fs::rename(&part, path).map_err(&failed))
        .inspect_err(|_| {
            // Logged only, since the error that left the file there is the one to report.
            if let Err(error) = recycle(&part) {
                tracing::warn!(file = %part.display(), %error, "a part file could not be removed");
            }
        })
}

/// Moves to the recycle bin the part files of `path` whose program no longer runs. A failure is
/// only logged, since it does not stand in the way of the write.
fn recycle_abandoned(path: &Path) {
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return;
    };
    // A bare file name has the empty path as its folder.
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // A folder that cannot be listed still takes the write.
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let file = entry.file_name();
        let writer = file.to_str().and_then(|file| writer_of(file, name));
        if writer.is_some_and(|process| !runs(process))
            && let Err(error) = recycle(&entry.path())
        {
            tracing::warn!(file = %entry.path().display(), %error, "a part file could not be removed");
        }
    }
}

/// The process that made `file`, when it is a part file of the target named `name`.
fn writer_of(file: &str, name: &str) -> Option<u32> {
    let (process, count) = file
        .strip_prefix(name)?
        .strip_prefix('.')?
        .strip_suffix(".part")?
        .split_once('-')?;
    count.parse::<u64>().ok()?;
    process.parse().ok()
}

/// Whether a process with the id `process` runs now. A system that cannot tell counts it as
/// running.
fn runs(process: u32) -> bool {
    let pid = Pid::from_u32(process);
    let Ok(mut system) = System::new() else {
        return true;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    system.process(pid).is_some()
}

/// `<name>.<process>-<count>.part` beside `path`, a name no other write uses.
fn part_of(path: &Path) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let mut part = path.as_os_str().to_owned();
    part.push(format!(".{}-{count}.part", std::process::id()));
    PathBuf::from(part)
}
