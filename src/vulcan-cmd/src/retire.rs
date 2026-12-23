// SPDX-License-Identifier: GPL-3.0-only
//! Retiring files the program itself no longer needs.
//!
//! Nothing here deletes permanently: a retired file goes to the recycle bin, where the user can
//! still restore it by hand.

use std::path::Path;

/// Moves `path` to the recycle bin.
#[cfg(target_os = "macos")]
fn move_to_bin(path: &Path) -> Result<(), trash::Error> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos};

    // The default method drives the file manager application, which needs an automation
    // permission a headless run lacks; this method asks the operating system directly.
    let mut context = trash::TrashContext::default();
    context.set_delete_method(DeleteMethod::NsFileManager);
    context.delete(path)
}

/// Moves `path` to the recycle bin.
#[cfg(not(target_os = "macos"))]
fn move_to_bin(path: &Path) -> Result<(), trash::Error> {
    trash::delete(path)
}

/// Moves `path`, a file or a folder, to the recycle bin. A failure is logged and reported to no
/// one, so that it never replaces the result of the operation that retires the path. On macOS it
/// asks the operating system directly, so it needs no automation permission.
pub fn recycle(path: &Path) {
    if let Err(fault) = move_to_bin(path) {
        tracing::warn!(
            path = %path.display(),
            %fault,
            "a file the program no longer needs could not be moved to the recycle bin"
        );
    }
}
