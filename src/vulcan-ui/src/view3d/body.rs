// SPDX-License-Identifier: AGPL-3.0-only
//! The sliced layers in place of the models: when they show and what is drawn of them.

#[cfg(test)]
mod tests;

use std::sync::Arc;

use eframe::egui;
use glam::DAffine3;
use vulcan_cmd::slice::SlicedBody;
use vulcan_render::ItemKind;

use super::Tool;
use super::picture::Extra;
use crate::PanelContext;
use crate::theme::{self, Role};

/// The body to draw in place of the models: the one of a slice that fits the plate, once built,
/// while the layers are `chosen` and no tool is on that works on the models.
pub(super) fn shown(
    cx: &PanelContext<'_>,
    chosen: bool,
    tool: Tool,
    supporting: bool,
) -> Option<Arc<SlicedBody>> {
    let works_on_models = supporting || !matches!(tool, Tool::Select | Tool::Measure);
    cx.sliced_body().filter(|_| chosen && !works_on_models)
}

/// What `body` draws: what is cured in `colour`, and over it what the layer fixes added and
/// removed in the colours of the layer picture.
pub(super) fn items(ctx: &egui::Context, body: &SlicedBody, colour: [f32; 3]) -> Vec<Extra> {
    let item = |mesh, colour, kind| Extra {
        mesh: Arc::clone(mesh),
        placement: DAffine3::IDENTITY,
        colour,
        kind,
    };
    let mark = |role| {
        let [r, g, b, _] = theme::colour(ctx, role).to_array();
        [r, g, b].map(|part| f32::from(part) / 255.0)
    };
    let mut items = Vec::new();
    if !body.cured.faces.is_empty() {
        items.push(item(&body.cured, colour, ItemKind::Solid));
    }
    for (mesh, role) in [(&body.added, Role::Added), (&body.removed, Role::Removed)] {
        if let Some(mesh) = mesh {
            items.push(item(mesh, mark(role), ItemKind::Finding));
        }
    }
    items
}
