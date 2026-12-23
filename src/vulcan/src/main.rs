// SPDX-License-Identifier: AGPL-3.0-only
//! The Vulcan Slicer program. With no arguments it opens the window. `vulcan serve [project]`
//! runs it without a window, controlled over MCP.
// A release build on Windows opens no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialogs;
mod logging;
mod serve;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use vulcan_ui::{AppDirs, ShellConfig};

use crate::dialogs::NativeFileDialogs;

/// What the arguments ask for.
enum Start {
    Window,
    Serve(Option<PathBuf>),
}

/// Process entry point. A build with the `profile` feature records scope times until the program
/// ends and then writes the profile file.
fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let start = match args.next() {
        None => Start::Window,
        Some(command) => {
            attach_console();
            let project = args.next().map(PathBuf::from);
            if command != "serve" || args.next().is_some() {
                tell("Usage: vulcan [serve [project]]");
                return ExitCode::FAILURE;
            }
            Start::Serve(project)
        }
    };
    let dirs = AppDirs::resolve();
    logging::init(dirs.as_ref().ok().map(|dirs| dirs.data.as_path()));
    let profile = vulcan_prof::start_from_env();
    let done = dirs
        .map_err(|error| format!("The per-user folders could not be found: {error}."))
        .and_then(|dirs| match start {
            Start::Window => window(dirs),
            Start::Serve(project) => serve::serve(&dirs.data, project),
        });
    if profile.finish().is_some()
        && let Some(error) = vulcan_prof::last_write_error()
    {
        tracing::error!("the profile could not be written: {error}");
    }
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            tell(&error);
            ExitCode::FAILURE
        }
    }
}

/// Opens the window over the folders `dirs` and runs it until the user quits.
fn window(dirs: AppDirs) -> Result<(), String> {
    let config = ShellConfig::new(dirs)
        .with_file_dialogs(Box::new(NativeFileDialogs))
        .with_remote_server(Box::new(vulcan_mcp::McpServer::new()));
    vulcan_ui::run(config).map_err(|error| format!("Vulcan Slicer could not start: {error}."))
}

/// Writes `line` to standard error, and to the log when that fails.
fn tell(line: &str) {
    if let Err(error) = writeln!(std::io::stderr().lock(), "{line}") {
        tracing::error!("standard error could not be written: {error}; the text was: {line}");
    }
}

/// Joins the console of the program that started this one, which a release build on Windows does
/// not do by itself. Without such a console nothing happens.
fn attach_console() {
    #[cfg(windows)]
    // SAFETY: the call takes a process id by value and touches no memory of this program.
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
