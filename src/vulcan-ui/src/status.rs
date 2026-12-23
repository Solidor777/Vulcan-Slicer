// SPDX-License-Identifier: GPL-3.0-only
//! The status bar: the last message at the left, the remote-control state and the project at the
//! right.

use std::path::Path;

use vulcan_cmd::Session;

use crate::{Strings, Text};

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

/// Draws the status bar into `ui`: `message`, or the ready text when there is none, and the
/// text of the project at the right edge, with `remote`, the remote-control text, left of it.
pub(crate) fn show(
    ui: &mut egui::Ui,
    strings: &Strings,
    session: &Session,
    message: Option<&str>,
    remote: Option<&str>,
) {
    ui.horizontal(|ui| {
        ui.label(message.unwrap_or_else(|| strings.text(Text::StatusReady)));
        let right = egui::Layout::right_to_left(egui::Align::Center);
        ui.with_layout(right, |ui| {
            ui.label(document_text(strings, session));
            if let Some(remote) = remote {
                ui.label(remote);
            }
        });
    });
}
