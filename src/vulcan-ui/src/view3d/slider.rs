// SPDX-License-Identifier: AGPL-3.0-only
//! The layer slider beside the picture: a box for the layer and a track from the lowest layer to
//! the highest, hatched where the layers are not sliced yet.

use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Stroke, TextEdit, Ui};
use vulcan_cmd::slice::SliceInfo;

use super::bars::View3dText;
use super::issues::{tick_layer, tick_text, ticks};
use super::section::show_layer;
use crate::PanelContext;

/// The width of the slider, in logical pixels.
pub(super) const WIDTH: f32 = 56.0;

/// The width of the track and the height of its knob, in logical pixels.
const TRACK: f32 = 16.0;
const KNOB: f32 = 6.0;

/// How long the line of a tick is, in logical pixels.
const TICK: f32 = 8.0;

/// The width of the line that marks the sliced layers, in logical pixels.
const LINE: f32 = 4.0;

/// The distance between the lines of the hatching, in logical pixels.
const HATCH: f32 = 5.0;

/// The layer, counted from 0, that `text` names among `layers` layers of `layer_mm` millimetres.
/// A whole number counts the layers from 1; a number with a decimal point or with "mm" is a
/// height, which names the layer that holds it.
fn typed(text: &str, layers: u32, layer_mm: f64) -> Option<u32> {
    let text = text.trim();
    let height = text.strip_suffix("mm").map(str::trim);
    let layer = match height.or(Some(text).filter(|text| text.contains('.'))) {
        Some(height) => (height.parse::<f64>().ok()? / layer_mm).floor(),
        None => text.parse::<f64>().ok()? - 1.0,
    };
    Some(layer.clamp(0.0, f64::from(layers.saturating_sub(1))) as u32)
}

/// The box above the track. `text` holds what is being typed.
fn layer_box(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    slice: &SliceInfo,
    layer: u32,
    text: &mut Option<String>,
) -> bool {
    let mut shown = text.clone().unwrap_or_else(|| (layer + 1).to_string());
    let label = cx.strings().text(View3dText::Layer).to_owned();
    let edit = TextEdit::singleline(&mut shown).desired_width(WIDTH - 8.0);
    let response = ui.add(edit).accessible_name(&label).on_hover_text(label);
    if response.has_focus() {
        *text = Some(shown);
        return true;
    }
    if let Some(entered) = text.take()
        && ui.input(|input| input.key_pressed(Key::Enter))
        && let Some(layer) = typed(&entered, slice.layers, slice.layer_mm)
    {
        show_layer(cx, layer);
        return true;
    }
    false
}

/// Hatches the part of the track `area` with diagonal lines.
fn hatch(painter: &egui::Painter, area: Rect) {
    let painter = painter.with_clip_rect(area);
    let line = Stroke::new(1.0, Color32::from_gray(130));
    let mut x = area.left() - area.height();
    while x < area.right() {
        let from = Pos2::new(x, area.bottom());
        painter.line_segment(
            [from, from + egui::vec2(area.height(), -area.height())],
            line,
        );
        x += HATCH;
    }
}

/// The layers that the turns of the mouse wheel in this frame ask for: one a notch, ten with
/// Shift, upwards positive. `part` keeps what a fine wheel or a touchpad has not yet filled.
fn notches(ui: &Ui, part: &mut f32) -> i32 {
    let a_notch = ui
        .ctx()
        .options(|options| options.input_options.line_scroll_speed);
    ui.input(|input| {
        let mut steps = 0;
        for event in &input.events {
            let egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            // Some systems turn the wheel sideways while Shift is held.
            let turned = if modifiers.shift {
                delta.x + delta.y
            } else {
                delta.y
            };
            *part += match unit {
                egui::MouseWheelUnit::Point => turned / a_notch,
                egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => turned,
            };
            let whole = part.trunc();
            *part -= whole;
            steps += whole as i32 * if modifiers.shift { 10 } else { 1 };
        }
        steps
    })
}

/// The slider of the `layers` of a slice, with layer `layer` shown. Says whether the person
/// took hold of it.
pub(super) fn show(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    slice: &SliceInfo,
    layer: u32,
    text: &mut Option<String>,
    wheel: &mut f32,
    shows_issues: bool,
) -> bool {
    ui.vertical(|ui| {
        ui.set_width(WIDTH);
        let typing = layer_box(ui, cx, slice, layer, text);
        let size = egui::vec2(WIDTH, ui.available_height());
        let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let track = Rect::from_center_size(area.center(), egui::vec2(TRACK, area.height()));
        let layers = slice.layers as f32;
        // The lowest layer is at the bottom.
        let y = |layers_below: f32| track.bottom() - track.height() * layers_below / layers;
        let painter = ui.painter_at(area);
        painter.rect_filled(track, 2.0, ui.visuals().extreme_bg_color);
        hatch(&painter, track);
        // A line, not the whole width, so that a sliced track does not look like a full bar.
        let line = egui::Rangef::point(track.center().x).expand(LINE / 2.0);
        for done in &slice.done {
            let part = Rect::from_x_y_ranges(line, y(done.end as f32)..=y(done.start as f32));
            painter.rect_filled(part, 0.0, ui.visuals().selection.bg_fill);
        }
        if shows_issues && slice.layers > 0 {
            let list = cx.issues();
            let view = cx.session().issue_view();
            let heights = cx.layer_heights();
            let height = track.height();
            for (above, kind) in ticks(&list, view, heights, slice.layers, height) {
                let at = track.bottom() - above - 0.5;
                let [red, green, blue] = kind.colour().map(|part| (part * 255.0).round() as u8);
                let across = egui::Rangef::new(track.right() + 2.0, track.right() + 2.0 + TICK);
                painter.hline(
                    across,
                    at,
                    Stroke::new(2.0, Color32::from_rgb(red, green, blue)),
                );
            }
            let pointed = response.hover_pos().and_then(|pos| {
                let above = track.bottom() - pos.y;
                tick_layer(&list, view, heights, slice.layers, height, above)
            });
            if let Some(layer) = pointed {
                let text = tick_text(cx, slice, layer);
                response.clone().on_hover_text_at_pointer(text);
            }
        }
        let knob = Rect::from_center_size(
            Pos2::new(track.center().x, y(layer as f32 + 0.5)),
            egui::vec2(TRACK + 8.0, KNOB),
        );
        painter.rect_filled(knob, 2.0, ui.visuals().strong_text_color());

        let top = slice.layers.saturating_sub(1);
        let mut wanted = None;
        if (response.clicked() || response.dragged())
            && let Some(pos) = response.interact_pointer_pos()
        {
            let below = (track.bottom() - pos.y) / track.height() * layers;
            wanted = Some(below.floor().clamp(0.0, top as f32) as u32);
        }
        if response.hovered() {
            let steps = notches(ui, wheel);
            if steps != 0 {
                wanted = Some(layer.saturating_add_signed(steps).min(top));
            }
        }
        if let Some(wanted) = wanted.filter(|&wanted| wanted != layer) {
            show_layer(cx, wanted);
        }
        typing || wanted.is_some() || response.dragged()
    })
    .inner
}
