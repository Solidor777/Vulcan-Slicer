// SPDX-License-Identifier: GPL-3.0-only
//! The status bar: the last message at the left, the remote-control state and the project at the
//! right.

use std::path::Path;
use std::time::Duration;

use vulcan_cmd::plate::{machine, tried};
use vulcan_cmd::{JobId, JobState, Jobs, Session};
use vulcan_graph::Document;

use crate::control::mark_status;
use crate::properties::slice_step;
use crate::strings::define_texts;
use crate::{Strings, Text};

define_texts! {
    enum StatusText {
        Stop => "status.stop" = "Stop",
        SaveAs => "status.save_as" = "Save as…",
        SavedUntried => "status.saved_untried" =
            "Saved. Files for this printer have not been tried on a real one.",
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

/// What the status bar says once the print file of the plate in `document` is saved; none when
/// files for its machine have been compared with those of another program.
pub(crate) fn saved_print(strings: &Strings, document: &Document) -> Option<String> {
    let (plate, _) = slice_step(document)?;
    let machine = machine(document, plate)?;
    (!tried(&machine)).then(|| strings.text(StatusText::SavedUntried).to_owned())
}

/// What the status bar shows at its left.
pub(crate) struct Told<'a> {
    /// The last message.
    pub(crate) message: Option<&'a str>,
    /// Whether the message is of a save that failed, so that Save as is offered beside it.
    pub(crate) offer_save_as: bool,
    /// What the pointer does with the tool that is on.
    pub(crate) hint: Option<&'a str>,
    /// How many supports the model has, in the Support workspace.
    pub(crate) supports: Option<&'a str>,
}

/// What a click in the status bar asked for.
pub(crate) enum Clicked {
    /// Stop this job.
    Stop(JobId),
    /// Save the project to another file.
    SaveAs,
}

/// Draws the status bar into `ui`: the message of `told`, or the ready text when there is none,
/// its tool hint, then each running job of `jobs` with its progress and a Stop button, and the
/// text of the project at the right edge, with `remote`, the remote-control text, left of it.
pub(crate) fn show(
    ui: &mut egui::Ui,
    strings: &Strings,
    session: &Session,
    jobs: &Jobs,
    told: Told<'_>,
    remote: Option<&str>,
) -> Option<Clicked> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        let message = told.message;
        let message = message.unwrap_or_else(|| strings.text(Text::StatusReady));
        mark_status(&ui.label(message));
        if told.offer_save_as && ui.button(strings.text(StatusText::SaveAs)).clicked() {
            clicked = Some(Clicked::SaveAs);
        }
        if let Some(hint) = told.hint {
            ui.separator();
            ui.weak(hint);
        }
        if let Some(supports) = told.supports {
            ui.separator();
            ui.label(supports);
        }
        for job in jobs.iter().filter(|job| job.state == JobState::Running) {
            ui.separator();
            mark_status(&ui.label(strings.message(&job.label)));
            let bar = egui::ProgressBar::new(job.progress)
                .desired_width(PROGRESS_WIDTH)
                .show_percentage();
            ui.add(bar);
            if ui.button(strings.text(StatusText::Stop)).clicked() {
                clicked = Some(Clicked::Stop(job.id));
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
    clicked
}
