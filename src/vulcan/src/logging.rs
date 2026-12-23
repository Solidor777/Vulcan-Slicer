// SPDX-License-Identifier: GPL-3.0-only
//! The executable's log: a file in the data folder, replaced on each run.

use std::fs::File;
use std::path::Path;
use std::sync::Mutex;

use tracing::Level;
use tracing_subscriber::filter::Targets;
#[cfg(feature = "profile")]
use tracing_subscriber::filter::{FilterExt, filter_fn};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{Layer, fmt};

/// The targets of libraries whose per-request lines stay out of the log below warning level: the
/// MCP library logs every connection and request at info level.
const QUIET_TARGETS: [&str; 1] = ["rmcp"];

/// The level filter of the log: info and above, and only warnings and errors from the
/// `QUIET_TARGETS`.
fn level_filter() -> Targets {
    QUIET_TARGETS.iter().fold(
        Targets::new().with_default(Level::INFO),
        |targets, target| targets.with_target(*target, Level::WARN),
    )
}

/// The subscriber that writes to `writer` through `level_filter`, with no ANSI colours.
fn subscriber<W>(writer: W) -> impl tracing::Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let log = fmt::layer().with_ansi(false).with_writer(writer);
    #[cfg(not(feature = "profile"))]
    let log = log.with_filter(level_filter());
    // The toolkit's timers are spans and frame marks for the profiler, not messages.
    #[cfg(feature = "profile")]
    let log = log.with_filter(
        level_filter().and(filter_fn(|metadata| !vulcan_ui::is_toolkit_timer(metadata))),
    );
    let subscriber = tracing_subscriber::registry().with(log);
    #[cfg(feature = "profile")]
    let subscriber = subscriber.with(vulcan_ui::toolkit_timers());
    subscriber
}

/// Installs the global subscriber that writes to `writer`. Records of the `log` crate are
/// forwarded to it. Returns whether it was installed; a subscriber that is already installed stays.
fn install<W>(writer: W) -> bool
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    subscriber(writer).try_init().is_ok()
}

/// The file name of the current run's log, inside the data folder.
const LOG_FILE: &str = "vulcan.log";

/// The file name the previous run's log is renamed to, inside the data folder.
const PREVIOUS_LOG_FILE: &str = "vulcan.previous.log";

/// Starts the log of this run in `data` and returns the new, empty file with the rotation error.
///
/// Creates `data` when it is missing. A log left by the run before is renamed over
/// `PREVIOUS_LOG_FILE`, so the log of the run before a crash survives one restart. When that
/// rename fails, the log file is still created or truncated and the rename error is returned
/// beside it, so the caller can record it in the new log. An error is returned only when the
/// folder or `LOG_FILE` itself cannot be made.
fn open_log(data: &Path) -> std::io::Result<(File, Option<std::io::Error>)> {
    std::fs::create_dir_all(data)?;
    let current = data.join(LOG_FILE);
    let rotation_error = if current.exists() {
        std::fs::rename(&current, data.join(PREVIOUS_LOG_FILE)).err()
    } else {
        None
    };
    Ok((File::create(current)?, rotation_error))
}

/// Chains a panic hook that writes the panic message and location through `tracing::error!`,
/// writes the profile recorded so far in a build that records one, and then calls the hook that
/// was installed before.
///
/// A release build on Windows has no console, so the default hook's standard-error output is lost;
/// the log file is where a panic can be read.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("{info}");
        vulcan_prof::write_now();
        previous(info);
    }));
}

/// Installs the global `tracing` subscriber: level INFO and above, no ANSI colours, and only warnings
/// and errors from the MCP library. Records from the `log` crate, which the windowing and graphics
/// toolkits use, are forwarded to it.
///
/// With `Some(data)` the output goes to the log file `open_log` opens there, a failed rotation of
/// the previous log is logged as a warning, and a panic hook logs panics. Without a folder, or
/// when `LOG_FILE` cannot be opened, the output goes to standard error, and a warning gives the
/// reason. A subscriber that is already installed stays in place.
pub(crate) fn init(data: Option<&Path>) {
    let opened = data.map(open_log);
    let (installed, file_sink, problem) = match opened {
        Some(Ok((file, rotation_error))) => (
            install(Mutex::new(file)),
            true,
            rotation_error.map(|error| format!("the previous log could not be replaced: {error}")),
        ),
        Some(Err(error)) => (
            install(std::io::stderr),
            false,
            Some(format!("the log file could not be opened: {error}")),
        ),
        None => (install(std::io::stderr), false, None),
    };
    if installed && file_sink {
        install_panic_hook();
    }
    if let (true, Some(reason)) = (installed, problem) {
        tracing::warn!("{reason}");
    }
}
