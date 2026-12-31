// SPDX-License-Identifier: AGPL-3.0-only
//! The colours of the slice on the models, and the legend in the view that names the colours by
//! layer.

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, Rect, Sense, Ui};
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{PeelValue, changes};
use vulcan_render::LayerColours;

use super::bars::View3dText;
use super::look::{self, ColourChoice};
use super::{Shared, lock};
use crate::PanelContext;
use crate::panel_context::plate_of;
use crate::preview::{Level, level_starts, levels, peel_limit, told, value_help, value_name};
use crate::theme::{self, Role};

/// The room between the legend and the sides of the view, in points.
const MARGIN: f32 = 8.0;
/// The side of the square of a colour, in points.
const SQUARE: f32 = 12.0;

/// The value chosen in the Peel panel over the layers of the last slice.
pub(super) struct Peel {
    value: PeelValue,
    /// The level of each layer, from the plate up.
    pub(super) levels: Vec<Level>,
    /// The values from which a layer is middle, high and top.
    starts: [f64; 3],
    /// The height of one layer, millimetres.
    pub(super) layer_mm: f64,
    /// The plate is no longer what was sliced.
    old: bool,
}

/// The chosen value over the last slice; none without a slice.
pub(super) fn peel(cx: &PanelContext<'_>) -> Option<Peel> {
    let info = cx.slice();
    if info.figures.is_empty() {
        return None;
    }
    vulcan_prof::scope!(crate::prof::UI, "view.peel");
    let session = cx.session();
    let value = session.peel_value();
    let changes = changes(&info.figures);
    let limit = peel_limit(session.editor().document(), plate_of(session), value);
    Some(Peel {
        value,
        levels: levels(value, &info.figures, &changes, limit),
        starts: level_starts(value, &info.figures, &changes, limit),
        layer_mm: info.figures_layer_mm,
        old: info.state != SliceState::Ready,
    })
}

/// Each layer of `layer_mm` millimetres in the colour of its level. What is above the last layer
/// keeps its own colour.
pub(super) fn peel_colours(ctx: &egui::Context, levels: &[Level], layer_mm: f64) -> LayerColours {
    let colours = levels
        .iter()
        .map(|level| theme::colour(ctx, level.role()).to_array());
    LayerColours {
        layer_mm,
        colours: colours.chain([look::NONE]).collect(),
    }
}

/// Draws the legend of the colours by layer in the top right corner of the view `rect`, while the
/// models wear them.
pub(super) fn legend(ui: &mut Ui, cx: &mut PanelContext<'_>, shared: &Mutex<Shared>, rect: Rect) {
    let choice = lock(shared).colours();
    let held = match choice {
        ColourChoice::Peel => match peel(cx) {
            Some(held) => Some(held),
            None => return,
        },
        ColourChoice::Zones | ColourChoice::Contact => {
            let table: Option<Arc<LayerColours>> =
                look::layer_colours(&lock(shared), ui.ctx(), cx, plate_of(cx.session()));
            if table.is_none() {
                return;
            }
            None
        }
        ColourChoice::Own | ColourChoice::Overhang => return,
    };
    // The legend takes the clicks on it, which would else reach the model behind it.
    let builder = egui::UiBuilder::new()
        .max_rect(rect.shrink(MARGIN))
        .layout(egui::Layout::top_down(egui::Align::Max))
        .sense(Sense::click_and_drag());
    ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(rect);
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            let strings = cx.strings();
            if let Some(peel) = &held {
                let help = value_help(strings, peel.value);
                ui.strong(strings.text(value_name(peel.value)))
                    .on_hover_text(help);
                if peel.old {
                    ui.weak(strings.text(View3dText::Old))
                        .on_hover_text(strings.text(View3dText::OldHelp));
                }
                let [middle, high, top] = peel.starts.map(|start| told(peel.value, start));
                let rows = [
                    (
                        Level::Low,
                        strings.format(View3dText::Under, &[("value", &middle)]),
                    ),
                    (
                        Level::Middle,
                        strings.format(View3dText::Between, &[("low", &middle), ("high", &high)]),
                    ),
                    (
                        Level::High,
                        strings.format(View3dText::Between, &[("low", &high), ("high", &top)]),
                    ),
                    (
                        Level::Top,
                        strings.format(View3dText::Over, &[("value", &top)]),
                    ),
                ];
                for (level, words) in rows {
                    let colour = theme::colour(ui.ctx(), level.role());
                    row(ui, colour.to_array(), &words, help);
                }
                let words = strings.text(View3dText::SuddenGrowth);
                let help = strings.text(View3dText::SuddenGrowthHelp);
                let colour = theme::colour(ui.ctx(), Level::Growth.role());
                row(ui, colour.to_array(), words, help);
            } else if choice == ColourChoice::Zones {
                let help = strings.text(View3dText::ZonesHelp);
                let words = strings.text(View3dText::BottomLayers);
                let colour = theme::colour(ui.ctx(), Role::Bottom);
                row(ui, colour.to_array(), words, help);
                let words = strings.text(View3dText::TransitionLayers);
                let colour = theme::colour(ui.ctx(), Role::Transition);
                row(ui, colour.to_array(), words, help);
            } else {
                let words = strings.text(View3dText::Contact);
                let help = strings.text(View3dText::ContactHelp);
                let colour = theme::colour(ui.ctx(), Role::Contact);
                row(ui, colour.to_array(), words, help);
            }
        });
    });
}

/// A square of `colour` and what it stands for.
fn row(ui: &mut Ui, [red, green, blue, _]: [u8; 4], words: &str, help: &str) {
    ui.horizontal(|ui| {
        let (square, response) = ui.allocate_exact_size(egui::Vec2::splat(SQUARE), Sense::hover());
        let colour = Color32::from_rgb(red, green, blue);
        ui.painter().rect_filled(square, 2.0, colour);
        response.on_hover_text(help);
        ui.label(words).on_hover_text(help);
    });
}
