// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The colours of the slice on the models, and the legend in the view that names the colours by
//! layer.

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, Rect, Sense, Ui};
use vulcan_cmd::slice::{SliceState, SlicedBody, Stand};
use vulcan_cmd::{PeelValue, PullVolume, changes};
use vulcan_render::{Detail, LayerColours, PartColours, UndersideColours};

use super::bars::View3dText;
use super::look::{self, ColourChoice};
use super::{Shared, lock};
use crate::PanelContext;
use crate::graph::name_of;
use crate::panel_context::plate_of;
use crate::preview::{
    Level, SHARES, level_starts, levels, peel_limit, told, value_help, value_name, values,
};
use crate::theme::{self, Role};

/// The room between the legend and the sides of the view, in points.
const MARGIN: f32 = 8.0;
/// The side of the square of a colour, in points.
const SQUARE: f32 = 12.0;
/// How high above the plate an underside counts as low, millimetres. Source: UVtools
/// (`LayerModel3DView`).
const LOW_MM: f64 = 3.0;
/// The shares of the largest layer from which the contact with the plate is rated weak, good
/// and excellent, percent. Source: UVtools (`LayerModel3DView`).
const WEAK_PERCENT: f64 = 5.0;
const GOOD_PERCENT: f64 = 15.0;
const EXCELLENT_PERCENT: f64 = 30.0;
/// The least contact that is one, square millimetres.
const NO_CONTACT_MM2: f64 = 0.001;

/// The value chosen in the Peel panel over the layers of the last slice.
pub(super) struct Peel {
    value: PeelValue,
    /// The level of each layer, from the plate up.
    pub(super) levels: Vec<Level>,
    /// The values from which a layer is middle, high and top.
    starts: [f64; 3],
    /// The number of each layer.
    values: Vec<f64>,
    /// The number that the shares of the colours are shares of.
    whole: f64,
    /// The largest that the printer states the value may be.
    limit: Option<f64>,
    /// Where each part is pulled, for the pull.
    volume: Option<Arc<PullVolume>>,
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
    let values = values(value, &info.figures, &changes);
    let volume = info.volume.filter(|_| value == PeelValue::Pull);
    // The parts are shares of what the strongest of them pulls, cups counted in, so that it
    // stands out, or of the printer's limit where that is lower. The layers are shares of the
    // limit, and of the largest layer where the printer states none.
    let whole = match &volume {
        Some(volume) => {
            let largest = volume.largest_n();
            limit.map_or(largest, |limit| limit.min(largest))
        }
        None => limit.unwrap_or_else(|| {
            values
                .iter()
                .fold(0.0, |most, number| number.abs().max(most))
        }),
    };
    let starts = match value {
        PeelValue::Pull => SHARES.map(|share| share * whole),
        _ => level_starts(value, &info.figures, &changes, limit),
    };
    Some(Peel {
        value,
        levels: levels(value, &info.figures, &changes, limit),
        starts,
        values,
        whole,
        limit,
        volume,
        layer_mm: info.figures_layer_mm,
        old: info.state != SliceState::Ready,
    })
}

/// The colours of the levels below [`Level::Growth`], each with the share of the whole at which it
/// stands.
fn ramp(ctx: &egui::Context) -> [([u8; 3], f32); 4] {
    let [middle, high, top] = SHARES.map(|share| share as f32);
    [
        (Level::Low, 0.0),
        (Level::Middle, middle),
        (Level::High, high),
        (Level::Top, top),
    ]
    .map(|(level, share)| {
        let [r, g, b, _] = theme::colour(ctx, level.role()).to_array();
        ([r, g, b], share)
    })
}

/// The colour of `ramp` at `share`, opaque.
fn blend(ramp: &[([u8; 3], f32); 4], share: f32) -> [u8; 4] {
    let mut colour = ramp[0].0;
    for pair in ramp.windows(2) {
        let [(low, from), (high, to)] = [pair[0], pair[1]];
        if share > from {
            let way = ((share - from) / (to - from)).min(1.0);
            colour = [0, 1, 2].map(|c| {
                (f32::from(low[c]) + (f32::from(high[c]) - f32::from(low[c])) * way).round() as u8
            });
        }
    }
    let [r, g, b] = colour;
    [r, g, b, 255]
}

/// The colours of `peel`: a blend by the share of each layer, for a risk the colour of its
/// level, and for the pull the colour of each part. A layer that grows suddenly has its own
/// colour throughout. What is above the last layer keeps its own colour.
pub(super) fn peel_colours(ctx: &egui::Context, peel: &Peel) -> LayerColours {
    let ramp = ramp(ctx);
    let colours = peel
        .levels
        .iter()
        .zip(&peel.values)
        .map(|(&level, &number)| {
            if level == Level::Growth || peel.value == PeelValue::Risk {
                theme::colour(ctx, level.role()).to_array()
            } else if peel.volume.is_some() {
                look::NONE
            } else {
                let share = if peel.whole > 0.0 {
                    number.abs() / peel.whole
                } else {
                    0.0
                };
                blend(&ramp, share as f32)
            }
        });
    let detail = peel.volume.as_ref().map_or(Detail::None, |volume| {
        Detail::Parts(PartColours {
            cell_mm: volume.cell_mm,
            size: volume.size,
            cells: Arc::clone(&volume.cells),
            whole: (peel.whole / volume.unit_n).max(1.0),
            ramp,
        })
    });
    LayerColours {
        layer_mm: peel.layer_mm,
        colours: colours.chain([look::NONE]).collect(),
        detail,
    }
}

/// The colours of the faces on the plate and of the low ones above it.
pub(super) fn undersides(ctx: &egui::Context) -> Detail {
    let rgb = |role| {
        let [r, g, b, _] = theme::colour(ctx, role).to_array();
        [r, g, b]
    };
    Detail::Undersides(UndersideColours {
        on_plate: rgb(Role::Contact),
        low: rgb(Role::LowUnderside),
        low_mm: LOW_MM,
    })
}

/// How well a print of which `contact_mm2` square millimetres lie on the plate, whose largest
/// layer is `largest_mm2`, is held: the share of the one in the other, percent, and a word.
fn rating(contact_mm2: f64, largest_mm2: f64) -> (f64, View3dText) {
    if contact_mm2 <= NO_CONTACT_MM2 {
        return (0.0, View3dText::NoContact);
    }
    let share = (contact_mm2 / largest_mm2.max(contact_mm2) * 100.0).min(100.0);
    let word = if share >= EXCELLENT_PERCENT {
        View3dText::Excellent
    } else if share >= GOOD_PERCENT {
        View3dText::Good
    } else if share >= WEAK_PERCENT {
        View3dText::Weak
    } else {
        View3dText::Poor
    };
    (share, word)
}

/// Draws the legend of the colours by layer in the top right corner of the view `rect`, while the
/// models wear them or the sliced layers `body` show what the layer fixes changed. Answers the
/// place it takes.
pub(super) fn legend(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    shared: &Mutex<Shared>,
    rect: Rect,
    body: Option<&SlicedBody>,
) -> Option<Rect> {
    let choice = lock(shared).colours();
    let held = match choice {
        ColourChoice::Peel => Some(peel(cx)?),
        ColourChoice::Zones | ColourChoice::Contact => {
            let table: Option<Arc<LayerColours>> =
                look::layer_colours(&lock(shared), ui.ctx(), cx, plate_of(cx.session()));
            table?;
            None
        }
        ColourChoice::Own | ColourChoice::Overhang => None,
    };
    let fixes = [
        (
            body.is_some_and(|body| body.removed.is_some()),
            Role::Removed,
            View3dText::LayersRemoved,
            View3dText::LayersRemovedHelp,
        ),
        (
            body.is_some_and(|body| body.added.is_some()),
            Role::Added,
            View3dText::LayersAdded,
            View3dText::LayersAddedHelp,
        ),
    ];
    let coloured = !matches!(choice, ColourChoice::Own | ColourChoice::Overhang);
    if !coloured && !fixes.iter().any(|fix| fix.0) {
        return None;
    }
    // The legend takes the clicks on it, which would else reach the model behind it.
    let builder = egui::UiBuilder::new()
        .max_rect(rect.shrink(MARGIN))
        .layout(egui::Layout::top_down(egui::Align::Max))
        .sense(Sense::click_and_drag());
    let drawn = ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(rect);
        let frame = egui::Frame::popup(ui.style()).show(ui, |ui| {
            let strings = cx.strings();
            if let Some(peel) = &held {
                let help = value_help(strings, peel.value);
                // The pull is what the colours are named after.
                let title = match peel.value {
                    PeelValue::Pull => strings.text(View3dText::Peel),
                    _ => strings.text(value_name(peel.value)),
                };
                ui.strong(title).on_hover_text(help);
                if peel.old {
                    ui.weak(strings.text(View3dText::Old))
                        .on_hover_text(strings.text(View3dText::OldHelp));
                }
                let [middle, high, top] = peel.starts.map(|start| told(peel.value, start));
                let help = match peel.value {
                    PeelValue::Pull => strings.text(View3dText::PullHelp),
                    _ => help,
                };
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
                // The squares join into one bar, which blends as the models do; a risk
                // is in steps.
                let next = [Level::Middle, Level::High, Level::Top, Level::Top];
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for ((level, words), next) in rows.into_iter().zip(next) {
                        let next = if peel.value == PeelValue::Risk {
                            level
                        } else {
                            next
                        };
                        let ends = [level, next].map(|level| theme::colour(ui.ctx(), level.role()));
                        blended_row(ui, ends, &words, help);
                    }
                });
                let words = strings.text(View3dText::SuddenGrowth);
                let help = strings.text(View3dText::SuddenGrowthHelp);
                let colour = theme::colour(ui.ctx(), Level::Growth.role());
                row(ui, colour.to_array(), words, help);
                if let Some(volume) = &peel.volume {
                    let value = told(peel.value, volume.largest_n());
                    let words = match peel.limit {
                        Some(limit) => {
                            let limit = told(peel.value, limit);
                            let args = [("value", value.as_str()), ("limit", &limit)];
                            strings.format(View3dText::LargestOfLimit, &args)
                        }
                        None => strings.format(View3dText::Largest, &[("value", &value)]),
                    };
                    ui.label(words)
                        .on_hover_text(strings.text(View3dText::LargestHelp));
                }
            } else if choice == ColourChoice::Zones {
                let help = strings.text(View3dText::ZonesHelp);
                let words = strings.text(View3dText::BottomLayers);
                let colour = theme::colour(ui.ctx(), Role::Bottom);
                row(ui, colour.to_array(), words, help);
                let words = strings.text(View3dText::TransitionLayers);
                let colour = theme::colour(ui.ctx(), Role::Transition);
                row(ui, colour.to_array(), words, help);
            } else if choice == ColourChoice::Contact {
                contact_legend(ui, cx, body.is_some());
            }
            for (_, role, words, help) in fixes.into_iter().filter(|fix| fix.0) {
                let strings = cx.strings();
                let colour = theme::colour(ui.ctx(), role);
                row(
                    ui,
                    colour.to_array(),
                    strings.text(words),
                    strings.text(help),
                );
            }
        });
        frame.response.rect
    });
    Some(drawn.inner)
}

/// The legend of the plate contact: its colours, and how well the last slice is held. The
/// sliced layers, `layered`, mark no low underside.
fn contact_legend(ui: &mut Ui, cx: &PanelContext<'_>, layered: bool) {
    let strings = cx.strings();
    let rows = [
        (Role::Contact, View3dText::OnPlate, View3dText::OnPlateHelp),
        (
            Role::Bottom,
            View3dText::BottomLayers,
            View3dText::ZonesHelp,
        ),
        (
            Role::Transition,
            View3dText::TransitionLayers,
            View3dText::ZonesHelp,
        ),
        (
            Role::LowUnderside,
            View3dText::LowUnderside,
            View3dText::LowUndersideHelp,
        ),
    ];
    for (role, words, help) in rows {
        if layered && role == Role::LowUnderside {
            continue;
        }
        let colour = theme::colour(ui.ctx(), role);
        row(
            ui,
            colour.to_array(),
            strings.text(words),
            strings.text(help),
        );
    }
    let help = strings.text(View3dText::ContactHelp);
    let info = cx.slice();
    let Some(first) = info.figures.first() else {
        ui.label(strings.text(View3dText::SliceForContact))
            .on_hover_text(help);
        return;
    };
    // Of several models that stand on the plate, the one held worst speaks for the plate.
    let worst = info.stands.iter().min_by(|a, b| {
        let share = |stand: &Stand| rating(stand.contact_mm2, stand.largest_mm2).0;
        share(a).total_cmp(&share(b))
    });
    // The area is that of the last slice.
    if info.state != SliceState::Ready {
        ui.weak(strings.text(View3dText::Old))
            .on_hover_text(strings.text(View3dText::OldHelp));
    }
    let (contact_mm2, largest_mm2) = match worst {
        Some(stand) => (stand.contact_mm2, stand.largest_mm2),
        None => {
            let largest = info.figures.iter().map(|figure| figure.area_mm2);
            (first.area_mm2, largest.fold(0.0, f64::max))
        }
    };
    let (share, word) = rating(contact_mm2, largest_mm2);
    let area = format!("{contact_mm2:.0}");
    let words = strings.format(View3dText::ContactArea, &[("area", &area)]);
    ui.label(words).on_hover_text(help);
    let share = format!("{share:.0}");
    let words = strings.format(View3dText::ContactShare, &[("share", &share)]);
    ui.label(words).on_hover_text(help);
    let mut words = strings.text(word).to_owned();
    if let Some(stand) = worst {
        let model = name_of(cx.session(), stand.model);
        let args = [("model", model.as_str()), ("words", &words)];
        words = strings.format(View3dText::OfModel, &args);
    }
    ui.strong(words).on_hover_text(help);
}

/// A square that blends from the first of `ends` at its top to the second at its bottom, and what
/// it stands for.
fn blended_row(ui: &mut Ui, [top, bottom]: [Color32; 2], words: &str, help: &str) {
    ui.horizontal(|ui| {
        let size = egui::vec2(SQUARE, ui.spacing().interact_size.y);
        let (square, response) = ui.allocate_exact_size(size, Sense::hover());
        let mut mesh = egui::Mesh::default();
        for (corner, colour) in [
            (square.left_top(), top),
            (square.right_top(), top),
            (square.right_bottom(), bottom),
            (square.left_bottom(), bottom),
        ] {
            mesh.colored_vertex(corner, colour);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().add(mesh);
        response.on_hover_text(help);
        ui.label(words).on_hover_text(help);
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
