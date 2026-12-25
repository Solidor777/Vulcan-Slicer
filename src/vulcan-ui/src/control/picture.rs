// SPDX-License-Identifier: GPL-3.0-only
//! Pictures of the window and of one panel.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::mutex::Mutex;
use egui::{ColorImage, Rect};
use egui_inspection::EncodedPng;
use vulcan_cmd::PanelId;
use vulcan_cmd::control::{ControlAnswer, ControlError, ControlReply, Picture};

use crate::app::ShellApp;
use crate::control::ControlText;

/// How long a picture is waited for before the call is refused.
const WAIT: Duration = Duration::from_secs(5);

/// The part of `image` that covers `rect`, given in points, for an image of `pixels_per_point`
/// pixels per point. A part that lies outside the image is cut off.
pub(super) fn crop(image: &ColorImage, rect: Rect, pixels_per_point: f32) -> ColorImage {
    let size = egui::vec2(image.width() as f32, image.height() as f32) / pixels_per_point;
    let inside = rect.intersect(Rect::from_min_size(egui::Pos2::ZERO, size));
    let region = Rect::from_min_max(inside.min, inside.max.max(inside.min));
    image.region(&region, Some(pixels_per_point))
}

/// A picture of the window that is not yet delivered. The toolkit is asked for it from the frame
/// after the one the call starts in, so the picture shows the changes answered before the call.
pub(super) struct Taking {
    /// The panel to cut out, or `None` for the whole window.
    panel: Option<PanelId>,
    /// When the call is refused.
    deadline: Instant,
    /// The window's image, once the toolkit has delivered it.
    shot: Arc<Mutex<Option<Arc<ColorImage>>>>,
    /// The pass in which this picture was first looked at.
    looked: Option<u64>,
    /// Whether the toolkit has been asked for the image.
    asked: bool,
}

impl Taking {
    /// Starts a picture. The toolkit is asked for the image by `poll`. Refused when `panel` is not shown.
    pub(super) fn start(app: &ShellApp, panel: Option<PanelId>) -> Result<Taking, ControlError> {
        if let Some(panel) = &panel
            && app.dock().panel_rect(panel).is_none()
        {
            return Err(not_shown(app, panel));
        }
        Ok(Taking {
            panel,
            deadline: Instant::now() + WAIT,
            shot: Arc::default(),
            looked: None,
            asked: false,
        })
    }

    /// The reply once the picture arrived or the time ran out, or `None` while it is awaited.
    /// It runs once a frame. A call in a later pass than the first asks the toolkit for a picture of
    /// the frame drawn next.
    ///
    /// The picture has one pixel per point, so a position in a call is a position in the picture.
    pub(super) fn poll(&mut self, ctx: &egui::Context, app: &ShellApp) -> Option<ControlReply> {
        let pass = ctx.cumulative_pass_nr();
        let looked = *self.looked.get_or_insert(pass);
        if pass > looked && !self.asked {
            let put = Arc::clone(&self.shot);
            ctx.request_screenshot(move |image| *put.lock() = Some(image));
            self.asked = true;
        }
        let Some(image) = self.shot.lock().take() else {
            return (Instant::now() >= self.deadline).then(|| Err(undrawn(app)));
        };
        let pixels_per_point = ctx.pixels_per_point();
        let cut;
        let shown = match &self.panel {
            Some(panel) => {
                let Some(rect) = app.dock().panel_rect(panel) else {
                    return Some(Err(not_shown(app, panel)));
                };
                cut = crop(&image, rect, pixels_per_point);
                &cut
            }
            None => image.as_ref(),
        };
        let encoded = EncodedPng::from_color_image_scaled(shown, 1.0 / pixels_per_point);
        Some(match encoded {
            Ok(png) => Ok(ControlAnswer::Picture(Picture {
                width: png.size[0],
                height: png.size[1],
                png: png.bytes,
            })),
            Err(_) => Err(undrawn(app)),
        })
    }
}

/// The refusal that says the window could not be drawn into an image.
fn undrawn(app: &ShellApp) -> ControlError {
    ControlError::Refused(app.strings().text(ControlText::NoPicture).to_owned())
}

/// The refusal that says `panel` is not shown.
fn not_shown(app: &ShellApp, panel: &PanelId) -> ControlError {
    let name = panel.to_string();
    ControlError::Refused(
        app.strings()
            .format(ControlText::NoPanel, &[("name", name.as_str())]),
    )
}
