// SPDX-License-Identifier: GPL-3.0-only
//! The status bar: the last message at the left, the remote-control state and the project at the
//! right.

use std::path::Path;
use std::time::Duration;

use vulcan_cmd::{JobId, JobState, Jobs, Session};

use crate::control::mark_status;
use crate::strings::define_texts;
use crate::{Strings, Text};

define_texts! {
    enum StatusText {
        Stop => "status.stop" = "Stop",
    }
}

/// The width of a job's progress bar, points.
const PROGRESS_WIDTH: f32 = 120.0;

/// The title of a project saved in `path`: the file's name, or the untitled text for a project
/// with no file.
pub(crate) fn file_title(strings: &Strings, path: Option<&Path>) -> String {
    match path.and_then(Path::file_name) {
        Some(name) => name.to_string_lossy().into_owned(),
        None => strings.text(Text::DocumentUntitled).to_owned(),
    }
}

/// The text that names the project: its file name, or the untitled text for a project with no
/// file. A modified project is marked as such.
pub(crate) fn document_text(strings: &Strings, session: &Session) -> String {
    let title = file_title(strings, session.path());
    if session.editor().is_modified() {
        return strings.format(Text::DocumentModified, &[("title", &title)]);
    }
    title
}

/// Draws the status bar into `ui`: `message`, or the ready text when there is none, then each
/// running job of `jobs` with its progress and a Stop button, and the text of the project at the
/// right edge, with `remote`, the remote-control text, left of it. Returns the job whose Stop was
/// clicked.
pub(crate) fn show(
    ui: &mut egui::Ui,
    strings: &Strings,
    session: &Session,
    jobs: &Jobs,
    message: Option<&str>,
    remote: Option<&str>,
) -> Option<JobId> {
    let mut stop = None;
    ui.horizontal(|ui| {
        let message = message.unwrap_or_else(|| strings.text(Text::StatusReady));
        mark_status(&ui.label(message));
        for job in jobs.iter().filter(|job| job.state == JobState::Running) {
            ui.separator();
            mark_status(&ui.label(strings.message(&job.label)));
            let bar = egui::ProgressBar::new(job.progress)
                .desired_width(PROGRESS_WIDTH)
                .show_percentage();
            ui.add(bar);
            if ui.button(strings.text(StatusText::Stop)).clicked() {
                stop = Some(job.id);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let right = egui::Layout::right_to_left(egui::Align::Center);
        ui.with_layout(right, |ui| {
            ui.label(document_text(strings, session));
            if let Some(remote) = remote {
                mark_status(&ui.label(remote));
            }
        });
    });
    stop
}
