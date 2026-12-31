// SPDX-License-Identifier: GPL-3.0-only
//! The control layer's interface half: simulated mouse and keys, the list of named controls, and
//! the requests that need the window.
//!
//! The requests and the channel are in `vulcan_cmd::control`; this module carries them out on the
//! interface thread, once per frame. Mouse and keys go through the toolkit's inspection plugin.
//! The engine answers what needs no window, and the rest ends here.

mod controls;
mod find;
mod input;
mod picture;

use vulcan_cmd::control::{ControlAnswer, ControlError, ControlRequest, ToolInfo};
use vulcan_graph::ParamSchema;

use crate::app::ShellApp;
use crate::strings::define_texts;

pub(crate) use controls::{mark_status, name_panel};
#[cfg(test)]
pub(crate) use input::take_unanswered;
pub(crate) use input::{Driver, Reply, input_unanswered, wake};
pub(crate) use picture::crop;

define_texts! {
    pub(crate) enum ControlText {
        /// Placeholders: `name`.
        None => "control.none" = "No control is named '{name}'.",
        /// Placeholders: `name`, `count`.
        Several => "control.several" = "{count} controls are named '{name}'. Use the id from the list of controls.",
        Disabled => "control.disabled" = "That control is turned off.",
        Outside => "control.outside" = "That point is outside the window.",
        Covered => "control.covered" = "Something else covers that control.",
        Escaped => "control.escaped" = "Escape was pressed, so the input was stopped.",
        Ended => "control.ended" = "Outside control was turned off, so the input was stopped.",
        NoPicture => "control.no_picture" = "No picture of the window could be taken.",
        /// Placeholders: `name`.
        NoPanel => "control.no_panel" = "The panel '{name}' is not on screen.",
        NoNodePoint => "control.no_node_point" = "A graph node's place cannot be asked for. Find it by its name in the list of controls.",
        /// Placeholders: `name`.
        NoTool => "control.no_tool" = "No tool is named '{name}'.",
        SelectStaysOn => "control.select_stays_on" = "Select stays on until another tool is turned on.",
    }
}

/// Carries out the requests that need the window, and keeps the ones that wait for a later frame:
/// a tool change and a picture.
#[derive(Default)]
pub(crate) struct Service {
    /// The tool changes made in an earlier frame, which answer after the frame that shows them.
    changed: Vec<Reply>,
    /// The pictures not yet delivered.
    pictures: Vec<(picture::Taking, Reply)>,
}

impl Service {
    /// Whether a call waits for a later frame, so frames must keep coming.
    pub(crate) fn busy(&self) -> bool {
        !self.changed.is_empty() || !self.pictures.is_empty()
    }

    /// Whether a call waits for a picture of the window, which only a drawn frame gives.
    pub(crate) fn needs_drawing(&self) -> bool {
        !self.pictures.is_empty()
    }

    /// Answers the changes made in the last frame, carries out `calls` in order, and answers the
    /// pictures that are over. Runs once per frame.
    pub(crate) fn serve(
        &mut self,
        ctx: &egui::Context,
        app: &mut ShellApp,
        calls: Vec<(ControlRequest, Reply)>,
    ) {
        for reply in std::mem::take(&mut self.changed) {
            reply(Ok(ControlAnswer::Done));
        }
        for (request, reply) in calls {
            self.handle(ctx, app, request, reply);
        }
        for (mut taking, reply) in std::mem::take(&mut self.pictures) {
            match taking.poll(ctx, app) {
                Some(answer) => reply(answer),
                None => self.pictures.push((taking, reply)),
            }
        }
        if self.busy() {
            ctx.request_repaint();
        }
    }

    /// Carries out one request, answering it now or keeping it for a later frame.
    fn handle(
        &mut self,
        ctx: &egui::Context,
        app: &mut ShellApp,
        request: ControlRequest,
        reply: Reply,
    ) {
        match request {
            ControlRequest::ListTools => reply(Ok(ControlAnswer::Tools(tools(app)))),
            ControlRequest::SetTool {
                tool,
                on,
                options: _,
            } => match set_tool(app, &tool, on) {
                Ok(()) => self.changed.push(reply),
                Err(error) => reply(Err(error)),
            },
            ControlRequest::ReadThemes => {
                reply(Ok(ControlAnswer::Themes(app.read_themes())));
            }
            ControlRequest::FindPoint(place) => {
                reply(find::find(ctx, app, &place).map(ControlAnswer::Found));
            }
            ControlRequest::Picture { panel } => match picture::Taking::start(app, panel) {
                Ok(taking) => self.pictures.push((taking, reply)),
                Err(error) => reply(Err(error)),
            },
            other => reply(Err(ControlError::BadRequest(format!(
                "not served: {other:?}"
            )))),
        }
    }
}

/// The tools of the 3D view, with the one that is on.
fn tools(app: &ShellApp) -> Vec<ToolInfo> {
    let options = ParamSchema::new(Vec::new()).expect("an empty schema is valid");
    app.tools()
        .into_iter()
        .map(|choice| ToolInfo {
            on: choice.id == app.tool(),
            id: choice.id,
            label: choice.label,
            options: options.clone(),
        })
        .collect()
}

/// Turns the tool `name` on or off. Turning a tool off turns Select on.
fn set_tool(app: &mut ShellApp, name: &str, on: bool) -> Result<(), ControlError> {
    let refused = |app: &ShellApp, text| {
        let strings = app.strings();
        ControlError::Refused(strings.format(text, &[("name", name)]))
    };
    if !app.tools().iter().any(|choice| choice.id == name) {
        return Err(refused(app, ControlText::NoTool));
    }
    let chosen = if on {
        name
    } else if name == SELECT {
        return Err(refused(app, ControlText::SelectStaysOn));
    } else if app.tool() == name {
        SELECT
    } else {
        return Ok(());
    };
    app.choose_tool(chosen)
}

/// The tool that is on when no other is.
const SELECT: &str = "select";
