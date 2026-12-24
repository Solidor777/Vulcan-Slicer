// SPDX-License-Identifier: AGPL-3.0-only
//! Writing a file so that its target is never half written.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::recycle;

#[cfg(test)]
mod tests;

/// Writes a part file beside `path` with `write`, flushes it to the disk and renames it to `path`.
/// When `write` or a file operation fails, `path` is as it was and the part file goes to the
/// recycle bin. `failed` makes the caller's error of a failed file operation.
///
/// Each call has a part file of its own, so of two writes to one target at the same time, the one
/// that ends last wins whole.
pub fn write_beside<E>(
    path: &Path,
    failed: impl Fn(io::Error) -> E,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<(), E> {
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

/// `<name>.<process>-<count>.part` beside `path`, a name no other write uses.
fn part_of(path: &Path) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let mut part = path.as_os_str().to_owned();
    part.push(format!(".{}-{count}.part", std::process::id()));
    PathBuf::from(part)
}
