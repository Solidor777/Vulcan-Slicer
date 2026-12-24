// SPDX-License-Identifier: GPL-3.0-only
//! What the shell asks when work could be lost, and what it keeps between runs for it: the
//! recent files, the dialog with buttons and the recovery dialog.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use std::path::{Path, PathBuf};

use egui::Context;
use serde_json::{Map, Value as Json};
use vulcan_cmd::{CommandId, ParamName, ParamValues, Value};
use vulcan_graph::working_folder::CrashedRun;

use crate::Strings;
use crate::strings::define_texts;

#[cfg(test)]
mod tests;

define_texts! {
    pub(crate) enum RecoveryText {
        Title => "recovery.title" = "Recover unsaved changes",
        Lead => "recovery.lead" = "Vulcan did not close properly. '{project}' has unsaved changes from {time}.",
        Recover => "recovery.recover" = "Recover",
        Discard => "recovery.discard" = "Discard",
    }
}

/// The most files the recent-files list holds.
pub(crate) const MAX_RECENT: usize = 10;

/// The name of the recent-files file in the data folder.
pub(crate) const RECENT_FILE: &str = "recent.json";

/// The `format` field of the recent-files file.
pub(crate) const RECENT_TAG: &str = "vulcan-recent";

/// The files opened or saved last, newest first, each once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RecentFiles {
    /// The paths, newest first. At most `MAX_RECENT`.
    paths: Vec<PathBuf>,
}

impl RecentFiles {
    /// The list of `paths`, newest first. Paths past `MAX_RECENT` are dropped.
    pub(crate) fn from_paths(mut paths: Vec<PathBuf>) -> RecentFiles {
        paths.truncate(MAX_RECENT);
        RecentFiles { paths }
    }

    /// Puts `path` first. An entry for the same path moves to the front instead of repeating,
    /// and the oldest entry drops out when the list grows past `MAX_RECENT`.
    pub(crate) fn add(&mut self, path: PathBuf) {
        self.paths.retain(|known| *known != path);
        self.paths.insert(0, path);
        self.paths.truncate(MAX_RECENT);
    }

    /// Takes `path` out of the list.
    pub(crate) fn remove(&mut self, path: &Path) {
        self.paths.retain(|known| known != path);
    }

    /// The paths, newest first.
    pub(crate) fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

/// The list of paths under `key` in a settings body.
fn path_list(body: &Map<String, Json>, key: &str) -> Result<Vec<PathBuf>, String> {
    let list = body.get(key).and_then(Json::as_array);
    let list = list.ok_or_else(|| format!("`{key}` is not a list"))?;
    let path = |item: &Json| item.as_str().map(PathBuf::from);
    let not_text = || format!("`{key}` holds a value that is not text");
    list.iter()
        .map(|item| path(item).ok_or_else(not_text))
        .collect()
}

/// The paths of `paths` that are valid Unicode text, as JSON values. A path that is not is left
/// out, because the file holds text.
fn path_values(paths: &[PathBuf]) -> Vec<Json> {
    paths
        .iter()
        .filter_map(|path| path.to_str())
        .map(Json::from)
        .collect()
}

/// The body of the recent-files file for `recent`.
pub(crate) fn recent_to_json(recent: &RecentFiles) -> Map<String, Json> {
    let mut body = Map::new();
    body.insert("paths".to_owned(), Json::Array(path_values(recent.paths())));
    body
}

/// The recent files a settings body holds.
pub(crate) fn recent_from_json(body: &Map<String, Json>) -> Result<RecentFiles, String> {
    Ok(RecentFiles::from_paths(path_list(body, "paths")?))
}

/// What the user decided in one frame of a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogAnswer {
    /// The dialog stays open.
    Open,
    /// The user chose the button at this position. Escape is the last button.
    Button(usize),
}

/// Draws a modal dialog over `ctx` with the heading `title`, a line of text for each of `lines`
/// and the `buttons`, and returns what the user decided.
///
/// `source` names the dialog's interface id. Enter chooses the first button only when no widget
/// has the keyboard focus, so a focused button keeps the Enter. Escape chooses the button at
/// `escape`, or nothing when it is `None`.
/// A click outside the window does nothing.
pub(crate) fn show_dialog(
    ctx: &Context,
    source: &str,
    title: &str,
    lines: &[String],
    buttons: &[&str],
    escape: Option<usize>,
) -> DialogAnswer {
    let mut clicked = None;
    let modal = egui::Modal::new(egui::Id::unique(source)).show(ctx, |ui| {
        ui.heading(title);
        for line in lines {
            ui.label(line);
        }
        ui.horizontal(|ui| {
            for (index, text) in buttons.iter().enumerate() {
                if ui.button(*text).clicked() {
                    clicked = Some(index);
                }
            }
        });
    });
    let closed = modal.should_close() && !modal.backdrop_response.clicked();
    let escaped = escape.filter(|_| closed);
    let enter = ctx.input(|input| input.key_pressed(egui::Key::Enter))
        && ctx.memory(|memory| memory.focused().is_none());
    match clicked {
        Some(index) => DialogAnswer::Button(index),
        None if escaped.is_some() => DialogAnswer::Button(escaped.unwrap_or_default()),
        None if enter => DialogAnswer::Button(0),
        None => DialogAnswer::Open,
    }
}

/// The local time of day of `time_ms`, milliseconds of Unix time, as `09:41`.
fn clock_text(time_ms: u64) -> String {
    let millisecond = i64::try_from(time_ms).unwrap_or(i64::MAX);
    let time = Timestamp::from_millisecond(millisecond).unwrap_or(Timestamp::MAX);
    let local = TimeZone::system().to_datetime(time);
    format!("{:02}:{:02}", local.hour(), local.minute())
}

/// One crashed run as the dialog offers it.
#[derive(Clone, Debug)]
pub(crate) struct Offer {
    /// The name the recovery commands know the run by.
    pub(crate) run: String,
    /// The name of the project.
    pub(crate) project: String,
    /// When the run last recorded its project, in milliseconds of Unix time.
    pub(crate) time_ms: u64,
}

impl Offer {
    /// The offer of the crashed run `run`.
    pub(crate) fn of(run: &CrashedRun) -> Offer {
        Offer {
            run: run.id.clone(),
            project: run.project.clone(),
            time_ms: run.time_ms,
        }
    }
}

/// The dialog that offers, one at a time, the projects the runs that crashed left behind.
pub(crate) struct RecoveryDialog {
    /// The runs not yet answered.
    offers: Vec<Offer>,
}

impl RecoveryDialog {
    /// A dialog for `offers`.
    pub(crate) fn new(offers: Vec<Offer>) -> RecoveryDialog {
        RecoveryDialog { offers }
    }

    /// Whether a run still waits for an answer.
    pub(crate) fn is_waiting(&self) -> bool {
        !self.offers.is_empty()
    }

    /// Keeps the offers whose run `is_offered` accepts.
    pub(crate) fn retain(&mut self, is_offered: impl Fn(&str) -> bool) {
        self.offers.retain(|offer| is_offered(&offer.run));
    }

    /// Draws the dialog over `ctx` for the first run not answered, and returns the command that
    /// does what the user chose, with its settings. Recover leaves the offer in place, because
    /// the recovery may still be refused, cancelled or fail. Draws nothing when every run is
    /// answered.
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        strings: &Strings,
    ) -> Option<(CommandId, ParamValues)> {
        let offer = self.offers.first()?;
        let time = clock_text(offer.time_ms);
        let args = [("project", offer.project.as_str()), ("time", time.as_str())];
        let lines = [strings.format(RecoveryText::Lead, &args)];
        let buttons = [
            strings.text(RecoveryText::Recover),
            strings.text(RecoveryText::Discard),
        ];
        let title = strings.text(RecoveryText::Title);
        let answer = show_dialog(ctx, "recovery_dialog", title, &lines, &buttons, None);
        let command = match answer {
            DialogAnswer::Open => return None,
            DialogAnswer::Button(0) => "file.recover",
            DialogAnswer::Button(_) => "file.discard_recovery",
        };
        let run = Value::Text(offer.run.clone());
        if answer != DialogAnswer::Button(0) {
            self.offers.remove(0);
        }
        let command = CommandId::parse(command).expect("a qualified name");
        let name = ParamName::new("run").expect("a setting name");
        Some((command, ParamValues::from([(name, run)])))
    }
}
