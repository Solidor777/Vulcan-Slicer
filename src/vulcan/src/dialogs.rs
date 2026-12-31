// SPDX-License-Identifier: GPL-3.0-only
//! The system open and save pickers.

use std::path::PathBuf;
use std::thread;

use rfd::FileDialog;
use vulcan_ui::{FileDialogs, FileKind, PendingPick};

/// The file pickers of the operating system, opened through `rfd`'s blocking dialog on a thread of
/// their own, so the application window keeps drawing and answering input while a picker is open.
pub struct NativeFileDialogs;

/// A dialog titled `title` that offers one filter for each of `kinds`, in their order. Without
/// kinds it offers every file.
fn dialog(title: &str, kinds: &[FileKind]) -> FileDialog {
    let dialog = FileDialog::new().set_title(title);
    kinds.iter().fold(dialog, |dialog, kind| {
        dialog.add_filter(&kind.name, &kind.extensions)
    })
}

/// Runs `show` on a new thread and returns the pick its answer arrives in. A thread that cannot be
/// started leaves the pick cancelled.
fn run_on_thread<T: Send + 'static>(
    show: impl FnOnce() -> Option<T> + Send + 'static,
) -> PendingPick<T> {
    let (reply, pending) = PendingPick::channel();
    let started = thread::Builder::new()
        .name("file-picker".to_owned())
        .spawn(move || reply.send(show()));
    if let Err(error) = started {
        tracing::error!(%error, "the file picker could not be opened");
    }
    pending
}

impl FileDialogs for NativeFileDialogs {
    /// Opens the system open picker and returns at once.
    fn pick_open(&self, title: &str, kinds: &[FileKind]) -> PendingPick {
        let (title, kinds) = (title.to_owned(), kinds.to_vec());
        run_on_thread(move || dialog(&title, &kinds).pick_file())
    }

    /// Opens the system open picker with several files selectable, and returns at once.
    fn pick_open_many(&self, title: &str, kinds: &[FileKind]) -> PendingPick<Vec<PathBuf>> {
        let (title, kinds) = (title.to_owned(), kinds.to_vec());
        run_on_thread(move || dialog(&title, &kinds).pick_files())
    }

    /// Opens the system save picker, starting with `suggested_name`, and returns at once.
    fn pick_save(&self, title: &str, kinds: &[FileKind], suggested_name: &str) -> PendingPick {
        let (title, kinds) = (title.to_owned(), kinds.to_vec());
        let suggested = suggested_name.to_owned();
        run_on_thread(move || dialog(&title, &kinds).set_file_name(suggested).save_file())
    }
}
