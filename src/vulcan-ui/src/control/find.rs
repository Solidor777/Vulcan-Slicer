// SPDX-License-Identifier: GPL-3.0-only
//! Finding where a point of the world shows in the window.

use glam::DVec3;
use vulcan_cmd::PanelId;
use vulcan_cmd::control::{ControlError, FindPlace, FoundPlace, FoundState};

use crate::app::ShellApp;
use crate::control::ControlText;
use crate::screen_point;

/// The panel that draws the 3D view.
const VIEW_PANEL: &str = "view.view3d";

/// Where `place` shows in the window now.
///
/// A world point goes through the camera of the 3D view drawn last. It is `Hidden` while no 3D
/// view shows, `Outside` behind the camera or past the view's edges, and `Covered` under a menu,
/// a dialog or a floating window. A step graph node is refused: the graph draws it under its
/// name, so the list of controls finds it.
pub(super) fn find(
    ctx: &egui::Context,
    app: &ShellApp,
    place: &FindPlace,
) -> Result<FoundPlace, ControlError> {
    let FindPlace::World(at) = place else {
        let refusal = app.strings().text(ControlText::NoNodePoint);
        return Err(ControlError::Refused(refusal.to_owned()));
    };
    let view = PanelId::parse(VIEW_PANEL).expect("a built-in panel id is valid");
    let found = |at, state| Ok(FoundPlace { at, state });
    if app.dock().panel_rect(&view).is_none() {
        return found(None, FoundState::Hidden);
    }
    let Some(pos) = screen_point(DVec3::from_array(*at)) else {
        return found(None, FoundState::Outside);
    };
    let under = ctx.layer_id_at(pos);
    let state = if under.is_some_and(|layer| layer.order != egui::Order::Background) {
        FoundState::Covered
    } else {
        FoundState::Visible
    };
    found(Some([f64::from(pos.x), f64::from(pos.y)]), state)
}
