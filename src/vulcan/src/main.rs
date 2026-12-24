// SPDX-License-Identifier: AGPL-3.0-only
//! The Vulcan Slicer program. With no arguments it opens the window, and with the paths of
//! project or model files it opens the window with them. `vulcan serve [project]` runs it without
//! a window, controlled over MCP.
// A release build on Windows opens no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialogs;
mod logging;
mod serve;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use vulcan_cmd::Format;
use vulcan_ui::{AppDirs, ShellConfig};

use crate::dialogs::NativeFileDialogs;

/// What the arguments ask for.
enum Start {
    /// The window, with these files.
    Window(Vec<PathBuf>),
    Serve(Option<PathBuf>),
}

/// Whether the argument `path` names a file the window takes: a project or a model file.
fn is_file(path: &Path) -> bool {
    Format::of(path).is_some()
        || path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("vulcan"))
}

/// How the program is run.
fn usage() -> String {
    let endings: Vec<&str> = Format::ALL
        .iter()
        .flat_map(|format| format.extensions())
        .copied()
        .collect();
    let models = endings.join(", ");
    format!("Usage: vulcan [project.vulcan or model files ({models}) ...] | vulcan serve [project]")
}

/// Process entry point. A build with the `profile` feature records scope times until the program
/// ends and then writes the profile file.
fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let start = if args.iter().all(|path| is_file(path)) {
        Start::Window(args)
    } else {
        attach_console();
        match args.split_first() {
            Some((command, rest)) if command.as_os_str() == "serve" && rest.len() <= 1 => {
                Start::Serve(rest.first().cloned())
            }
            _ => {
                tell(&usage());
                return ExitCode::FAILURE;
            }
        }
    };
    let dirs = AppDirs::resolve();
    logging::init(dirs.as_ref().ok().map(|dirs| dirs.data.as_path()));
    let profile = vulcan_prof::start_from_env();
    let done = dirs
        .map_err(|error| format!("The per-user folders could not be found: {error}."))
        .and_then(|dirs| match start {
            Start::Window(files) => window(dirs, files),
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

/// Opens the window over the folders `dirs` with `files` and runs it until the user quits.
fn window(dirs: AppDirs, files: Vec<PathBuf>) -> Result<(), String> {
    let config = ShellConfig::new(dirs)
        .with_files(files)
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
