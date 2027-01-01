// SPDX-License-Identifier: AGPL-3.0-only
//! The sliced layers in place of the models: when they show and what is drawn of them.

#[cfg(test)]
mod tests;

use std::sync::Arc;

use eframe::egui;
use glam::DAffine3;
use vulcan_cmd::slice::{BodyState, SlicedBody};
use vulcan_render::{Colours, Detail, ItemKind, LayerColours};

use super::Tool;
use super::bars::View3dText;
use super::picture::Extra;
use crate::Strings;
use crate::theme::{self, Role};

/// Whether the view is to show the sliced layers in place of the models: they are `chosen` and
/// no tool is on that works on the models.
pub(super) fn takes_over(chosen: bool, tool: Tool, supporting: bool) -> bool {
    let works_on_models = supporting || !matches!(tool, Tool::Select | Tool::Measure);
    chosen && !works_on_models
}

/// What colours the sliced layers, of what colours the models. Layer steps have no slopes to
/// read. The body is one mesh, in which supports and rafts cannot be told from a model without
/// supports, so no face of it is marked as a low underside.
pub(super) fn colours(models: Colours) -> Colours {
    match models {
        Colours::Overhang => Colours::Own,
        Colours::Layers(table) => {
            let mut table = LayerColours::clone(&table);
            if let Detail::Undersides(under) = &mut table.detail {
                // No face lower than the plate is left to mark.
                under.low_mm = 0.0;
            }
            Colours::Layers(Arc::new(table))
        }
        Colours::Own => Colours::Own,
    }
}

/// What the view says of sliced layers that are to show, with its hover text: that they are
/// being built, that they cannot be, or how narrow a gap they can show when that is wider than
/// a pixel of the print.
pub(super) fn note<'a>(
    strings: &'a Strings,
    state: BodyState,
    body: Option<&SlicedBody>,
) -> Option<(String, Option<&'a str>)> {
    let words = match state {
        BodyState::Absent => return None,
        // The faces are made after the last layer is drawn, and how long they take is not known.
        BodyState::Building(share) if share >= 1.0 => {
            strings.text(View3dText::LayersBuilding).to_owned()
        }
        BodyState::Building(share) => {
            let share = format!("{:.0}", (share * 100.0).floor());
            strings.format(View3dText::LayersBuildingShare, &[("share", &share)])
        }
        BodyState::Failed => strings.text(View3dText::LayersFailed).to_owned(),
        BodyState::Ready => {
            let size = format!("{:.2}", body?.gaps_mm()?);
            let words = strings.format(View3dText::LayersGaps, &[("size", &size)]);
            return Some((words, Some(strings.text(View3dText::LayersGapsHelp))));
        }
    };
    Some((words, None))
}

/// What `body` draws: what is cured in `colour`, and over it what the layer fixes added and
/// removed in the colours of the layer picture. What they removed shows through what hides it;
/// what they added does not, so that a part with material added inside or under it does not
/// look added as a whole.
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
    let marks = [
        (&body.added, Role::Added, ItemKind::Marking),
        (&body.removed, Role::Removed, ItemKind::Finding),
    ];
    for (mesh, role, kind) in marks {
        if let Some(mesh) = mesh {
            items.push(item(mesh, mark(role), kind));
        }
    }
    items
}
