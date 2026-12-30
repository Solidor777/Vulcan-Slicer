// SPDX-License-Identifier: AGPL-3.0-only
//! The layer picture: the pixels the printer lights at the layer looked at, with zoom and pan.

use std::sync::Arc;

use egui::{Color32, Key, Modifiers, Pos2, Rect, Sense, Stroke, Vec2};
use vulcan_cmd::plate::machine;
use vulcan_cmd::slice::SeenLayer;
use vulcan_profile::MachineValues;
use vulcan_task::{Queue, Task, TaskEnd};

use super::summary::{TimeLeft, grouped, state_line};
use crate::panel_context::follow_focus;
use crate::properties::slice_step;
use crate::strings::define_texts;
use crate::theme;
use crate::{PanelContext, PanelView};

define_texts! {
    enum LayerText {
        /// Placeholders: `number`, `count`.
        Heading => "preview.layer_of" = "Layer {number} of {count}",
        /// Placeholders: `height`, `area`.
        Measures => "preview.measures" = "Z {height} mm   {area} mm²",
        Fit => "preview.fit" = "Fit",
        Actual => "preview.actual" = "1:1",
        Picture => "preview.picture" = "Layer picture",
    }
}

/// The most screen pixels one printer pixel is shown across.
const MAX_ZOOM: f64 = 64.0;
/// The zoom from which the pixel grid is drawn, screen pixels per printer pixel.
const GRID_ZOOM: f64 = 4.0;
/// How fast the wheel zooms: the natural logarithm of the factor per point scrolled.
const WHEEL_ZOOM: f32 = 0.004;
/// The zoom factor of one press of + or -.
const KEY_ZOOM: f64 = 1.25;
/// How far one press of an arrow key pans, points.
const KEY_PAN: f32 = 40.0;
/// The least height of the picture, points.
const LEAST_HEIGHT: f32 = 80.0;
/// What an old layer is multiplied with, a grey.
const OLD_TINT: u8 = 110;

/// The part of a layer that fills the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Part {
    /// Where the picture's first dot starts, printer pixels from the layer's first.
    from: [f64; 2],
    /// Screen pixels per printer pixel across.
    zoom: f64,
    /// How much longer than wide one printer pixel is.
    tall: f64,
    /// The picture's size, screen pixels.
    size: [u32; 2],
    /// Whether the machine's screen is mirrored, which the picture turns back.
    mirrored: bool,
}

/// Screen pixels per printer pixel across and down, at the zoom `zoom` across, for pixels `tall`
/// times as long as wide.
fn scales(zoom: f64, tall: f64) -> [f64; 2] {
    [zoom, zoom * tall]
}

/// The grey bytes of `part` of a layer, row by row, as the plate is seen from above.
fn greys(seen: &SeenLayer, part: Part) -> Vec<u8> {
    let runs = &seen.runs;
    let step = scales(part.zoom, part.tall).map(f64::recip);
    let mut from = part.from;
    // A mirrored screen holds the layer flipped along X: the flipped part of it is read and each
    // row turned around.
    if part.mirrored {
        from[0] = f64::from(runs.width()) - from[0] - f64::from(part.size[0]) * step[0];
    }
    let mut grey = runs.picture(from, step, part.size);
    if part.mirrored {
        for row in grey.chunks_exact_mut(part.size[0] as usize) {
            row.reverse();
        }
    }
    grey
}

/// Where the person has zoomed and panned to.
#[derive(Debug, Clone, Copy)]
struct Look {
    /// Screen pixels per printer pixel across.
    zoom: f64,
    /// The printer pixel in the middle of the picture.
    centre: [f64; 2],
}

impl Look {
    /// The part of a layer that fills a picture of `dots` screen pixels.
    fn part(self, dots: [f64; 2], tall: f64, mirrored: bool) -> Part {
        let scale = scales(self.zoom, tall);
        Part {
            from: [0, 1].map(|axis| self.centre[axis] - dots[axis] / 2.0 / scale[axis]),
            zoom: self.zoom,
            tall,
            size: dots.map(|side| side as u32),
            mirrored,
        }
    }

    /// Zooms by `factor` within `range`, keeping still what is `off` screen pixels from the middle.
    fn zoom_by(&mut self, factor: f64, off: [f64; 2], range: [f64; 2], tall: f64) {
        let zoom = (self.zoom * factor).clamp(range[0], range[1]);
        let (old, new) = (scales(self.zoom, tall), scales(zoom, tall));
        for (axis, centre) in self.centre.iter_mut().enumerate() {
            *centre += off[axis] / old[axis] - off[axis] / new[axis];
        }
        self.zoom = zoom;
    }

    /// Moves what is shown by `by` screen pixels.
    fn pan(&mut self, by: [f64; 2], tall: f64) {
        let scale = scales(self.zoom, tall);
        for (axis, centre) in self.centre.iter_mut().enumerate() {
            *centre += by[axis] / scale[axis];
        }
    }
}

/// A texture with what it shows.
struct Drawn {
    of: Arc<SeenLayer>,
    part: Part,
    texture: egui::TextureHandle,
}

/// A picture being made on a worker.
struct Drawing {
    of: Arc<SeenLayer>,
    part: Part,
    task: Task<egui::ColorImage>,
}

/// The view of the layer picture.
#[derive(Default)]
pub(super) struct LayerPanel {
    /// None while the whole layer is fitted into the picture.
    look: Option<Look>,
    left: TimeLeft,
    drawn: Option<Drawn>,
    drawing: Option<Drawing>,
}

impl PanelView for LayerPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| self.show(ui, cx));
    }
}

impl LayerPanel {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let info = cx.slice();
        state_line(ui, cx, &info, &mut self.left);
        // A picture kept from before the plate was emptied is not shown.
        let Some(seen) = cx.seen_layer().filter(|_| info.layers > 0) else {
            return;
        };
        let strings = cx.strings();
        let number = grouped(u64::from(seen.index) + 1);
        let count = grouped(u64::from(info.layers));
        let args = [("number", number.as_str()), ("count", &count)];
        ui.strong(strings.format(LayerText::Heading, &args));
        let below = 2.0 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.y);
        let height = (ui.available_height() - below).max(LEAST_HEIGHT);
        let size = egui::vec2(ui.available_width(), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        self.picture(ui, cx, rect, response, &seen);
        // The layer is looked at through its middle; its number counts up to its top.
        let number = f64::from(seen.index);
        let height = format!("{:.2}", seen.z_mm * (number + 1.0) / (number + 0.5));
        let area = grouped(seen.area_mm2.round() as u64);
        let args = [("height", height.as_str()), ("area", &area)];
        ui.label(strings.format(LayerText::Measures, &args));
        ui.horizontal(|ui| {
            if ui.button(strings.text(LayerText::Fit)).clicked() {
                self.look = None;
                ui.ctx().request_repaint();
            }
            if ui.button(strings.text(LayerText::Actual)).clicked() {
                let centre = self.look.map_or_else(|| middle(&seen), |look| look.centre);
                self.look = Some(Look { zoom: 1.0, centre });
                ui.ctx().request_repaint();
            }
        });
    }

    /// Takes the wheel, drags and keys, then draws the part of the layer they lead to.
    fn picture(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PanelContext<'_>,
        rect: Rect,
        response: egui::Response,
        seen: &Arc<SeenLayer>,
    ) {
        let response = response.accessible_name(cx.strings().text(LayerText::Picture));
        let ppp = f64::from(ui.ctx().pixels_per_point());
        let dots =
            [rect.width(), rect.height()].map(|side| (f64::from(side) * ppp).round().max(1.0));
        let layer = [seen.runs.width(), seen.runs.height()].map(f64::from);
        let document = cx.session().editor().document();
        let machine = slice_step(document)
            .and_then(|(plate, _)| machine(document, plate))
            .map(|machine| MachineValues::of(&machine));
        let mirrored = machine.as_ref().is_some_and(|machine| machine.mirrored);
        let tall = machine.map_or(1.0, |machine| {
            let [wide, long] = machine.pixel_mm();
            long / wide
        });
        let fit = (dots[0] / layer[0]).min(dots[1] / (layer[1] * tall));
        let range = [fit.min(1.0), fit.max(MAX_ZOOM)];
        let fitted = Look {
            zoom: fit,
            centre: middle(seen),
        };
        let mut look = self.look.unwrap_or(fitted);
        let mut moved = false;
        let off = |at: Pos2| {
            let off = at - rect.center();
            [off.x, off.y].map(|off| f64::from(off) * ppp)
        };
        let screen = |by: Vec2| [by.x, by.y].map(|by| f64::from(by) * ppp);

        if response.hovered() {
            let (scroll, pinch, at) = ui.input(|input| {
                let at = input.pointer.latest_pos();
                (input.smooth_scroll_delta().y, input.zoom_delta(), at)
            });
            let factor = (scroll * WHEEL_ZOOM).exp() * pinch;
            if let Some(at) = at.filter(|_| factor != 1.0) {
                look.zoom_by(f64::from(factor), off(at), range, tall);
                moved = true;
            }
        }
        if response.dragged() {
            look.pan(screen(-response.drag_delta()), tall);
            moved = true;
        }
        if response.clicked() || response.drag_started() || cx.take_focus_request() {
            response.request_focus();
        }
        follow_focus(&response);
        if response.has_focus() && !cx.keys_blocked() {
            // The arrows pan here and do not move the focus to another widget.
            let filter = egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..egui::EventFilter::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            let (by, zoom) = ui.input_mut(|input| {
                let mut pressed = |key| input.consume_key(Modifiers::NONE, key);
                let mut by = Vec2::ZERO;
                for (key, step) in [
                    (Key::ArrowLeft, egui::vec2(-KEY_PAN, 0.0)),
                    (Key::ArrowRight, egui::vec2(KEY_PAN, 0.0)),
                    (Key::ArrowUp, egui::vec2(0.0, -KEY_PAN)),
                    (Key::ArrowDown, egui::vec2(0.0, KEY_PAN)),
                ] {
                    if pressed(key) {
                        by += step;
                    }
                }
                let mut zoom = 1.0;
                if pressed(Key::Plus) || pressed(Key::Equals) {
                    zoom *= KEY_ZOOM;
                }
                if pressed(Key::Minus) {
                    zoom /= KEY_ZOOM;
                }
                (by, zoom)
            });
            if by != Vec2::ZERO || zoom != 1.0 {
                look.pan(screen(by), tall);
                look.zoom_by(zoom, [0.0; 2], range, tall);
                moved = true;
            }
        }
        if moved {
            for (centre, side) in look.centre.iter_mut().zip(layer) {
                *centre = centre.clamp(0.0, side);
            }
            self.look = Some(look);
        }

        let part = look.part(dots, tall, mirrored);
        let scale = scales(part.zoom, tall);
        self.draw_texture(ui.ctx(), cx, seen, part);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::BLACK);
        // Where a printer pixel's near corner is on the screen.
        let at = |x: f64, y: f64| {
            let shift = [(x - part.from[0]) * scale[0], (y - part.from[1]) * scale[1]]
                .map(|by| (by / ppp) as f32);
            rect.min + egui::vec2(shift[0], shift[1])
        };
        if let Some(drawn) = &self.drawn {
            // Until the picture of this part comes, the last one is moved and scaled to it.
            let across_down = scales(drawn.part.zoom, drawn.part.tall);
            let [width, height] =
                [0, 1].map(|axis| f64::from(drawn.part.size[axis]) / across_down[axis]);
            let [x, y] = drawn.part.from;
            let area = Rect::from_min_max(at(x, y), at(x + width, y + height));
            let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
            let tint = if seen.old {
                Color32::from_gray(OLD_TINT)
            } else {
                Color32::WHITE
            };
            painter.image(drawn.texture.id(), area, whole, tint);
        }
        if part.zoom >= GRID_ZOOM {
            let stroke = Stroke::new(1.0 / ppp as f32, Color32::from_white_alpha(40));
            let shown = [0, 1].map(|axis| {
                let past = part.from[axis] + dots[axis] / scale[axis];
                part.from[axis].max(0.0).ceil() as u32..=past.min(layer[axis]).max(0.0) as u32
            });
            let (first, last) = (at(0.0, 0.0), at(layer[0], layer[1]));
            for column in shown[0].clone() {
                let x = at(f64::from(column), 0.0).x;
                painter.vline(x, first.y..=last.y, stroke);
            }
            for row in shown[1].clone() {
                let y = at(0.0, f64::from(row)).y;
                painter.hline(first.x..=last.x, y, stroke);
            }
        }
        // The edge of the build area, which black pixels alone do not show.
        let build_area = Rect::from_min_max(at(0.0, 0.0), at(layer[0], layer[1]));
        let edge = Stroke::new(1.0, Color32::from_gray(110));
        painter.rect_stroke(build_area, 0.0, edge, egui::StrokeKind::Outside);
        if response.has_focus() {
            let stroke = ui.visuals().widgets.active.bg_stroke;
            painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
        }
    }

    /// Takes in a picture that is made, and starts the next one when what is wanted differs from
    /// what is drawn.
    fn draw_texture(
        &mut self,
        ctx: &egui::Context,
        cx: &PanelContext<'_>,
        seen: &Arc<SeenLayer>,
        part: Part,
    ) {
        if let Some(mut drawing) = self.drawing.take() {
            match drawing.task.try_take() {
                None => self.drawing = Some(drawing),
                Some(TaskEnd::Done(image)) => {
                    let options = egui::TextureOptions::NEAREST;
                    self.drawn = Some(Drawn {
                        of: drawing.of,
                        part: drawing.part,
                        texture: ctx.load_texture("preview.layer", image, options),
                    });
                }
                Some(TaskEnd::Cancelled) => {}
                Some(TaskEnd::Panicked(text)) => {
                    tracing::error!(%text, "making a layer picture panicked");
                }
            }
        }
        let current = |of: &Arc<SeenLayer>, shown: Part| Arc::ptr_eq(of, seen) && shown == part;
        let drawn = self.drawn.as_ref();
        if self.drawing.is_some() || drawn.is_some_and(|drawn| current(&drawn.of, drawn.part)) {
            return;
        }
        let of = Arc::clone(seen);
        let task = cx
            .pool()
            .submit(Queue::Interface, "preview.layer", move |_| {
                let grey = greys(&of, part);
                egui::ColorImage::from_gray(part.size.map(|side| side as usize), &grey)
            });
        self.drawing = Some(Drawing {
            of: Arc::clone(seen),
            part,
            task,
        });
    }
}

/// The printer pixel in the middle of the layer.
fn middle(seen: &SeenLayer) -> [f64; 2] {
    [seen.runs.width(), seen.runs.height()].map(|side| f64::from(side) / 2.0)
}

#[cfg(test)]
mod tests;
