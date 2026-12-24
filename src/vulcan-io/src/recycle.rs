// SPDX-License-Identifier: GPL-3.0-only
//! Moving files to the recycle bin, where a person can still restore them by hand.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::mpsc::{self, Sender};
use std::thread;

#[cfg(test)]
mod tests;

/// A path to move, and where the result of the move goes.
type Request = (PathBuf, Sender<Result<(), trash::Error>>);

/// Moves `path`, a file or a folder, to the recycle bin. May be called from any thread. On macOS it
/// asks the operating system directly, so it needs no automation permission.
///
/// Every move runs on one thread that lives as long as the program: the Windows shell component
/// that moves files can crash the whole process when the threads that used it end.
pub fn recycle(path: &Path) -> Result<(), trash::Error> {
    static REQUESTS: LazyLock<Sender<Request>> = LazyLock::new(start);
    let (reply, result) = mpsc::channel();
    REQUESTS
        .send((path.to_owned(), reply))
        .expect("the recycle thread lives as long as the program");
    result
        .recv()
        .expect("the recycle thread answers every request")
}

/// Starts the thread that does the moves and returns where to send them.
fn start() -> Sender<Request> {
    let (requests, waiting) = mpsc::channel::<Request>();
    thread::spawn(move || {
        for (path, reply) in waiting {
            // The caller waits for the answer, so it is there to take it.
            reply.send(move_to_bin(&path)).ok();
        }
    });
    requests
}

#[cfg(target_os = "macos")]
fn move_to_bin(path: &Path) -> Result<(), trash::Error> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos};

    // The default method drives the file manager application, which needs an automation
    // permission a headless run lacks; this method asks the operating system directly.
    let mut context = trash::TrashContext::default();
    context.set_delete_method(DeleteMethod::NsFileManager);
    context.delete(path)
}

#[cfg(not(target_os = "macos"))]
fn move_to_bin(path: &Path) -> Result<(), trash::Error> {
    trash::delete(path)
}
