// SPDX-License-Identifier: AGPL-3.0-only
//! The layer slider beside the picture: a track from the lowest layer to the highest, hatched
//! where the layers are not sliced yet, with a knob for the layer shown and one for the lowest
//! layer shown, and a box for each.

use eframe::egui::{
    self, EventFilter, Key, Modifiers, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextEdit,
    Ui, WidgetInfo,
};
use vulcan_cmd::plate::print_settings;
use vulcan_cmd::slice::SliceInfo;
use vulcan_cmd::{Action, LayerFigure};
use vulcan_graph::ParamType;

use super::bars::View3dText;
use super::command_id;
use super::issues::{knob_text, shown_issues, tick_layer, tick_text, ticks};
use super::section::{show_layer, show_range};
use crate::PanelContext;
use crate::labels::shortcut_text;
use crate::lists::issues::kind_colour;
use crate::panel_context::plate_of;
use crate::shortcuts::claim_escape;
use crate::strings::define_texts;
use crate::theme::{self, Role};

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

define_texts! {
    enum SliderText {
        FromLayer => "view3d.from_layer" = "From layer",
        LayerKnob => "view3d.layer_knob" = "Layer knob",
        FromKnob => "view3d.from_knob" = "From layer knob",
        LayerKnobHelp => "view3d.layer_knob_help"
            = "The layer shown. Drag it up or down, or click it and use the arrow keys.",
        FromKnobHelp => "view3d.from_knob_help"
            = "The lowest layer shown. Drag it up to hide the layers below, and double-click it to show them again.",
        SmallestBottom => "view3d.smallest_bottom" = "Smallest bottom",
        SmallestBottomHelp => "view3d.smallest_bottom_help"
            = "Goes to the bottom layer that prints the least area. Bottom layers are the first ones, lit longer to stick to the plate.",
        LargestBottom => "view3d.largest_bottom" = "Largest bottom",
        LargestBottomHelp => "view3d.largest_bottom_help"
            = "Goes to the bottom layer that prints the most area.",
        Smallest => "view3d.smallest_layer" = "Smallest layer",
        SmallestHelp => "view3d.smallest_layer_help"
            = "Goes to the layer above the bottom ones that prints the least area.",
        Largest => "view3d.largest_layer" = "Largest layer",
        LargestHelp => "view3d.largest_layer_help"
            = "Goes to the layer above the bottom ones that prints the most area.",
        NotSliced => "view3d.not_sliced" = "Slice first.",
        RightClick => "view3d.slider_right_click"
            = "Right click to go to the smallest or largest layer.",
    }
}

/// What the track says on hover: how to jump, and the key of each step of the layer shown.
fn track_help(cx: &PanelContext<'_>) -> String {
    let mut text = cx.strings().text(SliderText::RightClick).to_owned();
    let command = command_id("view.layer");
    let def = cx.session().registry().command(&command);
    let options = def.and_then(|def| {
        def.params.defs().iter().find_map(|param| match &param.ty {
            ParamType::Choice { options } => Some(options),
            _ => None,
        })
    });
    for option in options.into_iter().flatten() {
        let action = Action::Choice {
            command: command.clone(),
            option: option.id.clone(),
        };
        if let Some(key) = shortcut_text(cx.session(), &action, cx.platform()) {
            text = format!("{text}\n{}: {key}", option.label);
        }
    }
    text
}

/// One of the two knobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Knob {
    /// The layer shown.
    Upper,
    /// The lowest layer shown.
    Lower,
}

/// What the slider keeps between frames.
#[derive(Debug, Default)]
pub(super) struct Slider {
    /// The text being typed in the box of the layer shown.
    text: Option<String>,
    /// The text being typed in the box of the lowest layer shown.
    from_text: Option<String>,
    /// The part of a notch of the mouse wheel not yet acted on.
    wheel: f32,
    /// The knob that the press on the track took.
    held: Option<Knob>,
}

/// Of the layers of `figures` from `first` up to `end` that cure something, the one that cures the
/// least area and the one that cures the most, each the lowest of several alike.
fn extremes(figures: &[LayerFigure], first: usize, end: usize) -> [Option<u32>; 2] {
    let end = end.min(figures.len());
    let lit = || (first..end).filter(|&layer| figures[layer].area_mm2 > 0.0);
    let area = |a: &usize, b: &usize| figures[*a].area_mm2.total_cmp(&figures[*b].area_mm2);
    [lit().min_by(area), lit().rev().max_by(area)].map(|layer| layer.map(|layer| layer as u32))
}

/// The menu of the slider: goes to the smallest and the largest layer, of the bottom layers and
/// of the others.
fn jumps(ui: &mut Ui, cx: &mut PanelContext<'_>, slice: &SliceInfo) {
    let session = cx.session();
    let print = print_settings(session.editor().document(), plate_of(session));
    let bottom = print.map_or(0, |print| print.bottom_layers) as usize;
    let [bottom_least, bottom_most] = extremes(&slice.figures, 0, bottom);
    let [least, most] = extremes(&slice.figures, bottom, slice.figures.len());
    for (layer, text, help) in [
        (
            bottom_least,
            SliderText::SmallestBottom,
            SliderText::SmallestBottomHelp,
        ),
        (
            bottom_most,
            SliderText::LargestBottom,
            SliderText::LargestBottomHelp,
        ),
        (least, SliderText::Smallest, SliderText::SmallestHelp),
        (most, SliderText::Largest, SliderText::LargestHelp),
    ] {
        let button = egui::Button::new(cx.strings().text(text));
        let response = ui
            .add_enabled(layer.is_some(), button)
            .on_hover_text(cx.strings().text(help))
            .on_disabled_hover_text(cx.strings().text(SliderText::NotSliced));
        if let Some(layer) = layer.filter(|_| response.clicked()) {
            show_layer(cx, layer);
            ui.close();
        }
    }
}

/// Writes what stands beside the knob at the height `at`, left of the slider `column`, no higher
/// than `ceiling`, under which the cube and the legend of the view are.
fn beside_knob(ui: &Ui, column: Rect, at: f32, ceiling: f32, text: String) {
    let ink = theme::colour(ui.ctx(), Role::Text);
    let galley = ui
        .painter()
        .layout_no_wrap(text, egui::FontId::proportional(13.0), ink);
    let size = galley.size() + egui::Vec2::splat(6.0);
    let lowest = (column.bottom() - size.y).max(ceiling);
    let top = (at - size.y / 2.0).clamp(ceiling, lowest);
    // The view ends at the room between the controls left of the column.
    let right = column.left() - ui.spacing().item_spacing.x - 4.0;
    let area = Rect::from_min_size(Pos2::new(right - size.x, top), size);
    let said = ui.interact(area, ui.scope_id().with("knob_place"), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, galley.text()));
    let fill = theme::veil(ui.ctx(), Role::Panel, 210);
    ui.painter().rect_filled(area, 3.0, fill);
    ui.painter()
        .galley(area.min + egui::Vec2::splat(3.0), galley, ink);
}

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

/// A box for a layer, which shows `layer` and answers the layer entered in it. `text` holds what
/// is being typed; the box says so too.
fn layer_box(
    ui: &mut Ui,
    label: String,
    slice: &SliceInfo,
    layer: u32,
    text: &mut Option<String>,
) -> (bool, Option<u32>) {
    let mut shown = text.clone().unwrap_or_else(|| (layer + 1).to_string());
    let edit = TextEdit::singleline(&mut shown).desired_width(WIDTH - 8.0);
    let response = ui.add(edit).accessible_name(&label).on_hover_text(label);
    if response.has_focus() {
        claim_escape(ui.ctx());
        *text = Some(shown);
        return (true, None);
    }
    let entered = text
        .take()
        .filter(|_| ui.input(|input| input.key_pressed(Key::Enter)))
        .and_then(|entered| typed(&entered, slice.layers, slice.layer_mm));
    (false, entered)
}

/// The knob at `rect`, which can have the focus, and the layers the arrow keys move it by while
/// it has it, upwards positive.
fn knob(ui: &mut Ui, id: egui::Id, rect: Rect) -> (Response, i32) {
    let response = ui.interact(rect, id, Sense::focusable_noninteractive());
    if !response.has_focus() {
        return (response, 0);
    }
    let filter = EventFilter {
        vertical_arrows: true,
        ..EventFilter::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    let steps = ui.input_mut(|input| {
        let up = input.count_and_consume_key(Modifiers::NONE, Key::ArrowUp);
        let down = input.count_and_consume_key(Modifiers::NONE, Key::ArrowDown);
        up as i32 - down as i32
    });
    (response, steps)
}

/// The knob that a press at the height `at` takes: the nearer one, of the knobs of layer `layer`
/// at the height `upper` and of the lowest layer shown at `lower`.
fn nearer(at: f32, layer: u32, upper: f32, lower: f32) -> Knob {
    let (to_upper, to_lower) = ((at - upper).abs(), (at - lower).abs());
    // Two knobs on one layer are parted by the side of the press. At the lowest layer only the
    // upper one can move.
    if layer > 0 && (to_lower < to_upper || (to_lower == to_upper && at > upper)) {
        Knob::Lower
    } else {
        Knob::Upper
    }
}

/// Hatches the part of the track `area` with diagonal lines.
fn hatch(painter: &egui::Painter, area: Rect) {
    let painter = painter.with_clip_rect(area);
    let line = Stroke::new(1.0, theme::colour(painter.ctx(), Role::WeakText));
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

impl Slider {
    /// The slider of the layers of `slice`, with `shown`, the layer shown and the lowest one
    /// shown where that is not the plate. Says whether the person took hold of it.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        slice: &SliceInfo,
        shown: (u32, Option<u32>),
        shows_issues: bool,
        ceiling: f32,
    ) -> bool {
        let (layer, from) = shown;
        let low = from.unwrap_or(0);
        ui.vertical(|ui| {
            ui.set_width(WIDTH);
            let label = cx.strings().text(View3dText::Layer).to_owned();
            let (typing, entered) = layer_box(ui, label, slice, layer, &mut self.text);
            if let Some(entered) = entered {
                show_layer(cx, entered);
            }
            let spacing = ui.spacing();
            let below = spacing.interact_size.y + spacing.item_spacing.y;
            let size = egui::vec2(WIDTH, (ui.available_height() - below).max(0.0));
            let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let track = Rect::from_center_size(area.center(), egui::vec2(TRACK, area.height()));
            let layers = slice.layers as f32;
            // The lowest layer is at the bottom.
            let y = |layers_below: f32| track.bottom() - track.height() * layers_below / layers;
            let painter = ui.painter_at(area.expand2(egui::vec2(0.0, KNOB)));
            painter.rect_filled(track, 2.0, ui.visuals().extreme_bg_color);
            hatch(&painter, track);
            // A line, not the whole width, so that a sliced track does not look like a full bar.
            let line = egui::Rangef::point(track.center().x).expand(LINE / 2.0);
            for done in &slice.done {
                let part = Rect::from_x_y_ranges(line, y(done.end as f32)..=y(done.start as f32));
                painter.rect_filled(part, 0.0, ui.visuals().selection.bg_fill);
            }
            let mut on_tick = false;
            if shows_issues && slice.layers > 0 {
                let rows = shown_issues(cx);
                let heights = cx.layer_heights();
                let height = track.height();
                for (above, kind) in ticks(&rows, heights, slice.layers, height) {
                    let at = track.bottom() - above - 0.5;
                    let across = egui::Rangef::new(track.right() + 2.0, track.right() + 2.0 + TICK);
                    painter.hline(across, at, Stroke::new(2.0, kind_colour(ui.ctx(), kind)));
                }
                let pointed = response.hover_pos().and_then(|pos| {
                    let above = track.bottom() - pos.y;
                    tick_layer(&rows, heights, slice.layers, height, above)
                });
                if let Some(layer) = pointed {
                    on_tick = true;
                    let text = tick_text(cx, slice, layer);
                    response.clone().on_hover_text_at_pointer(text);
                }
            }
            let knob_at = |layer: u32| {
                Rect::from_center_size(
                    Pos2::new(track.center().x, y(layer as f32 + 0.5)),
                    egui::vec2(TRACK + 8.0, KNOB),
                )
            };
            let (upper, lower) = (knob_at(layer), knob_at(low));
            let ids = [
                ui.scope_id().with("lower_knob"),
                ui.scope_id().with("upper_knob"),
            ];
            let (lower_knob, lower_steps) = knob(ui, ids[0], lower);
            let (upper_knob, upper_steps) = knob(ui, ids[1], upper);
            // A knob says what it is in place of what the track says.
            let on_knob = response
                .hover_pos()
                .is_some_and(|at| upper.contains(at) || lower.contains(at));
            if !on_tick && !on_knob {
                response.clone().on_hover_text(track_help(cx));
            }
            for (knob, text, at) in [
                (&lower_knob, SliderText::FromKnob, low),
                (&upper_knob, SliderText::LayerKnob, layer),
            ] {
                let label = cx.strings().text(text);
                let number = f64::from(at) + 1.0;
                knob.widget_info(|| WidgetInfo::slider(true, number, label));
            }
            if !on_tick {
                for (knob, help) in [
                    (&lower_knob, SliderText::FromKnobHelp),
                    (&upper_knob, SliderText::LayerKnobHelp),
                ] {
                    let help = cx.strings().text(help);
                    knob.clone()
                        .on_hover_text(format!("{help}\n{}", track_help(cx)));
                }
            }
            for (rect, knob) in [(lower, &lower_knob), (upper, &upper_knob)] {
                painter.rect_filled(rect, 2.0, ui.visuals().strong_text_color());
                if knob.has_focus() {
                    let ring = Stroke::new(2.0, theme::colour(ui.ctx(), Role::Focus));
                    painter.rect_stroke(rect, 2.0, ring, StrokeKind::Outside);
                }
            }

            let place = knob_text(cx, slice, layer);
            beside_knob(ui, area, upper.center().y, ceiling, place);
            response.context_menu(|ui| jumps(ui, cx, slice));

            let top = slice.layers.saturating_sub(1);
            // The layer a knob is asked to go to.
            let mut wanted = None;
            if (response.is_pointer_button_down_on() || response.clicked())
                && let Some(pos) = response.interact_pointer_pos()
            {
                let held = *self.held.get_or_insert_with(|| {
                    match nearer(pos.y, layer, upper.center().y, lower.center().y) {
                        // With no lower end the track is that of one knob, and only the lower
                        // knob itself draws one up.
                        Knob::Lower if from.is_none() && !lower.contains(pos) => Knob::Upper,
                        knob => knob,
                    }
                });
                let id = ids[usize::from(held == Knob::Upper)];
                ui.memory_mut(|memory| memory.request_focus(id));
                if response.double_clicked() && held == Knob::Lower {
                    show_range(cx, None, layer);
                } else if response.clicked() || response.dragged() {
                    let below = (track.bottom() - pos.y) / track.height() * layers;
                    wanted = Some((held, below.floor().clamp(0.0, top as f32) as u32));
                }
            }
            if !response.is_pointer_button_down_on() {
                self.held = None;
            }
            if response.hovered() {
                let steps = notches(ui, &mut self.wheel);
                if steps != 0 {
                    wanted = Some((Knob::Upper, layer.saturating_add_signed(steps).min(top)));
                }
            }
            for (knob, steps, at) in [
                (Knob::Lower, lower_steps, low),
                (Knob::Upper, upper_steps, layer),
            ] {
                if steps != 0 {
                    wanted = Some((knob, at.saturating_add_signed(steps).min(top)));
                }
            }

            let label = cx.strings().text(SliderText::FromLayer).to_owned();
            let (typing_from, entered) = layer_box(ui, label, slice, low, &mut self.from_text);
            if let Some(entered) = entered {
                wanted = Some((Knob::Lower, entered));
            }
            match wanted {
                Some((Knob::Upper, wanted)) if wanted != layer => show_layer(cx, wanted),
                // The lower end never passes the layer shown.
                Some((Knob::Lower, wanted)) if wanted.min(layer) != low => {
                    show_range(cx, Some(wanted.min(layer)), layer);
                }
                _ => {}
            }
            typing || typing_from || wanted.is_some() || response.dragged()
        })
        .inner
    }
}

#[cfg(test)]
mod tests;
