// SPDX-License-Identifier: AGPL-3.0-only
//! The layer picture: the pixels the printer lights at the layer looked at, with zoom and pan,
//! the issues and repairs marked on them and the comparison with other layers.

use std::sync::Arc;

use egui::{Color32, CursorIcon, Key, Modifiers, Pos2, Rect, Sense, Stroke, Vec2};
use vulcan_cmd::plate::machine;
use vulcan_cmd::slice::{LayerRuns, SeenLayer};
use vulcan_cmd::{IssueList, ParamValues, Registrar, RegistryError};
use vulcan_graph::{Value, built_in_name as name};
use vulcan_profile::MachineValues;
use vulcan_task::{Queue, Task, TaskEnd};

use self::compare::{Compare, With};
use self::marks::Marks;
use super::summary::{TimeLeft, grouped, state_line};
use crate::panel_context::follow_focus;
use crate::properties::slice_step;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::theme;
use crate::{PanelContext, PanelView};

mod compare;
mod marks;

/// Registers the command of the layer picture.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    compare::register(registrar)
}

define_texts! {
    enum LayerText {
        /// Placeholders: `number`, `count`.
        Heading => "preview.layer_of" = "Layer {number} of {count}",
        /// Placeholders: `height`, `area`.
        Measures => "preview.measures" = "Z {height} mm   {area} mm²",
        Fit => "preview.fit" = "Fit",
        Actual => "preview.actual" = "1:1",
        Picture => "preview.picture" = "Layer picture",
        SplitLine => "preview.split_line" = "Split line",
        SplitLineHelp => "preview.split_line_help" = "Drag to move the split.",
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
/// How wide the split line is grabbed, points.
const SPLIT_GRAB: f32 = 9.0;
/// The room left round the issue the picture moves to, as a share of the issue.
const ISSUE_ROOM: f64 = 0.25;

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
fn greys(runs: &LayerRuns, part: Part) -> Vec<u8> {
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

/// All that a picture of a layer is made from.
#[derive(Clone)]
struct Scene {
    seen: Arc<SeenLayer>,
    /// The layers compared with that are drawn, each with its offset from `seen`.
    near: Vec<(i32, Arc<SeenLayer>)>,
    compare: Compare,
    /// The first dot column right of the split line.
    split: u32,
    /// How many layers the plate has.
    layers: u32,
    issues: Arc<IssueList>,
    /// The key of the chosen issue.
    chosen: Option<String>,
    pixel_mm: [f64; 2],
    part: Part,
}

impl Scene {
    fn marks(&self) -> Marks<'_> {
        Marks {
            issues: &self.issues,
            chosen: self.chosen.as_deref(),
            pixel_mm: self.pixel_mm,
        }
    }

    /// Whether this gives the same picture as `other`.
    fn same(&self, other: &Scene) -> bool {
        Arc::ptr_eq(&self.seen, &other.seen)
            && self.near.len() == other.near.len()
            && self
                .near
                .iter()
                .zip(&other.near)
                .all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
            && self.compare == other.compare
            && self.split == other.split
            && self.layers == other.layers
            && Arc::ptr_eq(&self.issues, &other.issues)
            && self.chosen == other.chosen
            && self.pixel_mm == other.pixel_mm
            && self.part == other.part
    }

    /// The colours of the dots, row by row: the greys of the layer, then the comparison, then what
    /// the fixes changed, then the issues. Right of a split line, the other layer of the split.
    fn colours(&self) -> Vec<Color32> {
        let grey = greys(&self.seen.runs, self.part);
        let mut dots: Vec<Color32> = grey.iter().map(|&grey| Color32::from_gray(grey)).collect();
        let others: Vec<(i32, Vec<u8>)> = self
            .near
            .iter()
            .filter(|_| self.compare.with != With::Split)
            .map(|(offset, layer)| (*offset, greys(&layer.runs, self.part)))
            .collect();
        self.compare.colour(&mut dots, &grey, &others);
        marks::repairs(&mut dots, &self.seen, self.part);
        self.marks().colour(&mut dots, &grey, &self.seen, self.part);
        if self.compare.with != With::Split {
            return dots;
        }
        let width = self.part.size[0] as usize;
        let split = (self.split as usize).min(width);
        let other = self.near.first().map(|(_, layer)| {
            let grey = greys(&layer.runs, self.part);
            let mut dots: Vec<Color32> =
                grey.iter().map(|&grey| Color32::from_gray(grey)).collect();
            marks::repairs(&mut dots, layer, self.part);
            self.marks().colour(&mut dots, &grey, layer, self.part);
            dots
        });
        // Below the plate and above the top there is nothing; a layer still being drawn leaves
        // this one in its place.
        let past_the_end = self.compare.offsets().first().is_some_and(|&offset| {
            let layer = self.seen.index.checked_add_signed(offset);
            layer.is_none_or(|layer| layer >= self.layers)
        });
        if let Some(other) = other {
            for (row, other) in dots.chunks_exact_mut(width).zip(other.chunks_exact(width)) {
                row[split..].copy_from_slice(&other[split..]);
            }
        } else if past_the_end {
            for row in dots.chunks_exact_mut(width) {
                row[split..].fill(Color32::BLACK);
            }
        }
        dots
    }

    /// The layer shown at the dot column `x`.
    fn layer_at(&self, x: f64) -> Option<&Arc<SeenLayer>> {
        if self.compare.with == With::Split && x >= f64::from(self.split) {
            return self.near.first().map(|(_, layer)| layer);
        }
        Some(&self.seen)
    }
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
    of: Scene,
    texture: egui::TextureHandle,
}

/// A picture being made on a worker.
struct Drawing {
    of: Scene,
    task: Task<egui::ColorImage>,
}

/// The view of the layer picture.
pub(super) struct LayerPanel {
    /// None while the whole layer is fitted into the picture.
    look: Option<Look>,
    left: TimeLeft,
    drawn: Option<Drawn>,
    drawing: Option<Drawing>,
    /// Where the split line stands, as a share of the picture's width.
    split: f32,
    /// The key of the chosen issue the picture has moved to.
    moved_to: Option<String>,
    /// The layer and the offsets the layers compared with were last asked for.
    asked: Option<(Arc<SeenLayer>, Vec<i32>)>,
}

impl Default for LayerPanel {
    fn default() -> LayerPanel {
        LayerPanel {
            look: None,
            left: TimeLeft::default(),
            drawn: None,
            drawing: None,
            split: 0.5,
            moved_to: None,
            asked: None,
        }
    }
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
        self.picture(ui, cx, rect, response, &seen, info.layers);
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
            compare::menu(ui, cx);
        });
    }

    /// Asks for the layers compared with and gives those that are drawn, each with its offset.
    fn near(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        seen: &Arc<SeenLayer>,
        offsets: Vec<i32>,
    ) -> Vec<(i32, Arc<SeenLayer>)> {
        let near = offsets
            .iter()
            .filter_map(|&offset| Some((offset, cx.seen_near(offset)?)))
            .collect();
        cx.look_near(offsets.clone());
        let same = self
            .asked
            .as_ref()
            .is_some_and(|(of, asked)| Arc::ptr_eq(of, seen) && *asked == offsets);
        if !same {
            // A picture that was kept is there at once, without a task to wake the window.
            ctx.request_repaint();
            self.asked = Some((Arc::clone(seen), offsets));
        }
        near
    }

    /// Takes the wheel, drags and keys, then draws the part of the layer they lead to.
    fn picture(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PanelContext<'_>,
        rect: Rect,
        response: egui::Response,
        seen: &Arc<SeenLayer>,
        layers: u32,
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
        let pixel_mm = machine.map_or([1.0; 2], |machine| machine.pixel_mm());
        let tall = pixel_mm[1] / pixel_mm[0];
        let fit = (dots[0] / layer[0]).min(dots[1] / (layer[1] * tall));
        let range = [fit.min(1.0), fit.max(MAX_ZOOM)];
        let fitted = Look {
            zoom: fit,
            centre: middle(seen),
        };
        let issues = cx.issues();
        let chosen = cx.session().issue().map(str::to_owned);
        if chosen.is_none() {
            self.moved_to = None;
        } else if chosen != self.moved_to
            && let Some(issue) = issues
                .issues
                .iter()
                .find(|issue| Some(&issue.key) == chosen.as_ref())
        {
            let marks = Marks {
                issues: &issues,
                chosen: chosen.as_deref(),
                pixel_mm,
            };
            let [first, past] = marks.box_px(issue, seen.runs.height());
            let [wide, long] = [0, 1].map(|axis| (past[axis] - first[axis]) * (1.0 + ISSUE_ROOM));
            let zoom = (dots[0] / wide).min(dots[1] / (long * tall));
            self.look = Some(Look {
                zoom: zoom.clamp(range[0], range[1]),
                centre: [0, 1].map(|axis| (first[axis] + past[axis]) / 2.0),
            });
            self.moved_to.clone_from(&chosen);
        }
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
        let compare = Compare::chosen();
        let near = self.near(ui.ctx(), cx, seen, compare.offsets());
        let split_line = (compare.with == With::Split).then(|| {
            let x = rect.left() + rect.width() * self.split;
            let grab = Rect::from_center_size(
                egui::pos2(x, rect.center().y),
                egui::vec2(SPLIT_GRAB, rect.height()),
            );
            let line = ui
                .interact(grab, response.id.with("split"), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text(cx.strings().text(LayerText::SplitLineHelp))
                .accessible_name(cx.strings().text(LayerText::SplitLine));
            if let Some(at) = line.interact_pointer_pos() {
                self.split = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            }
            rect.left() + rect.width() * self.split
        });
        let scene = Scene {
            seen: Arc::clone(seen),
            near,
            compare,
            split: (f64::from(self.split) * dots[0]).round() as u32,
            layers,
            issues,
            chosen,
            pixel_mm,
            part,
        };
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            let dot = screen(at - rect.min);
            let place = [0, 1].map(|axis| part.from[axis] + dot[axis] / scale[axis]);
            let marks = scene.marks();
            let found = scene
                .layer_at(dot[0])
                .and_then(|layer| marks.at(layer, place, mirrored));
            if let Some(issue) = found.filter(|issue| scene.chosen.as_ref() != Some(&issue.key)) {
                let key = ParamValues::from([(name("key"), Value::Text(issue.key.clone()))]);
                cx.run_command(command_id("issue.go_to"), key, None);
            }
        }
        self.draw_texture(ui.ctx(), cx, &scene);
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
            let shown = drawn.of.part;
            let across_down = scales(shown.zoom, shown.tall);
            let [width, height] =
                [0, 1].map(|axis| f64::from(shown.size[axis]) / across_down[axis]);
            let [x, y] = shown.from;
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
        if let Some(x) = split_line {
            let stroke = Stroke::new(1.0, Color32::from_gray(200));
            painter.vline(x, rect.y_range(), stroke);
        }
        // Lines from the edges of the picture to the box of the chosen issue.
        let pointed = scene.issues.issues.iter().find(|issue| {
            let here = issue.layers.as_ref();
            Some(&issue.key) == scene.chosen.as_ref()
                && here.is_none_or(|layers| layers.contains(&seen.index))
        });
        if let Some(issue) = pointed {
            let [[x0, y0], [x1, y1]] = scene.marks().box_px(issue, seen.runs.height());
            let around = Rect::from_min_max(at(x0, y0), at(x1, y1));
            let middle = around.center();
            let stroke = Stroke::new(1.0, marks::colour_of(issue.kind));
            for [from, to] in [
                [egui::pos2(rect.left(), middle.y), around.left_center()],
                [around.right_center(), egui::pos2(rect.right(), middle.y)],
                [egui::pos2(middle.x, rect.top()), around.center_top()],
                [around.center_bottom(), egui::pos2(middle.x, rect.bottom())],
            ] {
                painter.line_segment([from, to], stroke);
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
    fn draw_texture(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>, scene: &Scene) {
        if let Some(mut drawing) = self.drawing.take() {
            match drawing.task.try_take() {
                None => self.drawing = Some(drawing),
                Some(TaskEnd::Done(image)) => {
                    let options = egui::TextureOptions::NEAREST;
                    self.drawn = Some(Drawn {
                        of: drawing.of,
                        texture: ctx.load_texture("preview.layer", image, options),
                    });
                }
                Some(TaskEnd::Cancelled) => {}
                Some(TaskEnd::Panicked(text)) => {
                    tracing::error!(%text, "making a layer picture panicked");
                }
            }
        }
        let drawn = self.drawn.as_ref();
        if self.drawing.is_some() || drawn.is_some_and(|drawn| drawn.of.same(scene)) {
            return;
        }
        let of = scene.clone();
        let task = cx
            .pool()
            .submit(Queue::Interface, "preview.layer", move |_| {
                let size = of.part.size.map(|side| side as usize);
                egui::ColorImage::new(size, of.colours())
            });
        self.drawing = Some(Drawing {
            of: scene.clone(),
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
