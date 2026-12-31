// SPDX-License-Identifier: AGPL-3.0-only
//! The rulers, the scale bar and the map of the layer picture.

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};
use vulcan_cmd::slice::SeenLayer;

use super::super::round_step;
use super::{Frame, Part, Turn, greys};
use crate::strings::define_texts;
use crate::theme::{self, Role};

define_texts! {
    pub(super) enum RulerText {
        Map => "preview.map_view" = "Map view",
        MapHelp => "preview.map_view_help" = "Drag to move the picture.",
    }
}

/// How wide a ruler is, points.
const RULER: f32 = 16.0;
/// The least points between two marks of a ruler.
const MARK_ROOM: f64 = 60.0;
/// The points a scale bar is at least long.
const BAR_ROOM: f64 = 80.0;
/// The longer side of the map, points and dots.
pub(super) const MAP_SIDE: u32 = 160;
/// The room between the map and the picture's corner, points.
const MAP_GAP: f32 = 8.0;

/// Draws the ruler along the top, the one down the left side and the scale bar of a plate of
/// `layer` pixels of `pixel_mm`.
pub(super) fn paint(painter: &Painter, frame: Frame, layer: [f64; 2], pixel_mm: [f64; 2]) {
    let rect = frame.rect;
    let plate_mm = |at: Pos2| {
        let [x, y] = frame.place(at);
        [x * pixel_mm[0], (layer[1] - y) * pixel_mm[1]]
    };
    let themed = |role| theme::colour(painter.ctx(), role);
    let text = themed(Role::Text);
    // A plate under what is written, which stands over the layer.
    let plate = themed(Role::Panel).gamma_multiply(0.85);
    let stroke = Stroke::new(1.0, themed(Role::Grid));
    let font = FontId::proportional(10.0);
    let mut per_point = 0.0;
    for along in 0..2 {
        let length = f64::from(rect.size()[along]);
        let point = |way: f32| {
            let mut at = rect.min;
            at[along] += way;
            at
        };
        // A turned picture runs the plate's y along the top.
        let axis = if frame.part.turn.turned {
            1 - along
        } else {
            along
        };
        let (first, last) = (
            plate_mm(point(0.0))[axis],
            plate_mm(point(rect.size()[along]))[axis],
        );
        let mm_a_point = (last - first) / length;
        if along == 0 {
            per_point = mm_a_point.abs();
        }
        let mut side = rect.size();
        side[1 - along] = RULER;
        let strip = Rect::from_min_size(rect.min, side);
        painter.rect_filled(strip, 0.0, plate);
        let step = round_step(mm_a_point.abs() * MARK_ROOM);
        let size = layer[axis] * pixel_mm[axis];
        let low = first.min(last).max(0.0);
        let high = first.max(last).min(size);
        let mut mark = (low / step).ceil();
        while mark * step <= high {
            let mm = mark * step;
            let at = point(((mm - first) / mm_a_point) as f32);
            let mut end = at;
            end[1 - along] += RULER;
            let mut start = at;
            start[1 - along] += RULER * 0.6;
            painter.line_segment([start, end], stroke);
            let label = format!("{}", (mm * 1000.0).round() / 1000.0);
            let place = at + vec2(2.0, 1.0);
            painter.text(place, Align2::LEFT_TOP, label, font.clone(), text);
            mark += 1.0;
        }
    }
    let length = round_step(per_point * BAR_ROOM);
    let start = rect.left_bottom() + vec2(RULER + 8.0, -10.0);
    let end = start + vec2((length / per_point) as f32, 0.0);
    let bar = Stroke::new(2.0, text);
    let label = format!("{length} mm");
    let galley = painter.layout_no_wrap(label, font, text);
    let written = Align2::LEFT_BOTTOM.anchor_size(start - vec2(0.0, 5.0), galley.size());
    let ends = Rect::from_two_pos(start - vec2(0.0, 4.0), end + vec2(0.0, 4.0));
    painter.rect_filled(written.union(ends).expand(3.0), 2.0, plate);
    painter.line_segment([start, end], bar);
    for at in [start, end] {
        painter.line_segment([at - vec2(0.0, 4.0), at + vec2(0.0, 4.0)], bar);
    }
    painter.galley(written.min, galley, text);
}

/// The whole of a layer in a picture whose longer side has [`MAP_SIDE`] dots, turned as the
/// picture is.
pub(super) fn map_image(
    seen: &SeenLayer,
    mirrored: bool,
    tall: f64,
    turn: Turn,
) -> egui::ColorImage {
    let layer = [seen.runs.width(), seen.runs.height()].map(f64::from);
    let zoom = f64::from(MAP_SIDE) / layer[0].max(layer[1] * tall);
    let size = [layer[0] * zoom, layer[1] * zoom * tall].map(|side| side.round().max(1.0) as u32);
    let part = Part {
        from: [0.0; 2],
        zoom,
        tall,
        size,
        mirrored,
        turn,
    };
    let dots = greys(&seen.runs, part);
    let dots: Vec<Color32> = dots.into_iter().map(Color32::from_gray).collect();
    let (dots, size) = turn.image(dots, size);
    egui::ColorImage::new(size.map(|side| side as usize), dots)
}

/// Where a map of `size` points stands in `rect`.
pub(super) fn map_place(rect: Rect, size: Vec2) -> Rect {
    let corner = pos2(
        rect.right() - MAP_GAP - size.x,
        rect.top() + MAP_GAP + RULER,
    );
    Rect::from_min_size(corner, size)
}

/// Draws the map at `map` with the box of what `frame` shows of a layer of `layer` pixels.
pub(super) fn paint_map(
    painter: &Painter,
    map: Rect,
    texture: egui::TextureId,
    frame: Frame,
    layer: [f64; 2],
) {
    painter.rect_filled(map, 0.0, Color32::BLACK);
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    painter.image(texture, map, whole, Color32::WHITE);
    let on_map = |at: Pos2| {
        let place = frame.place(at);
        map_point(map, frame.part.turn, layer, place)
    };
    let shown = Rect::from_two_pos(on_map(frame.rect.min), on_map(frame.rect.max));
    let themed = |role| theme::colour(painter.ctx(), role);
    let outline = Stroke::new(1.0, themed(Role::Selected));
    painter.rect_stroke(shown.intersect(map), 0.0, outline, StrokeKind::Inside);
    let edge = Stroke::new(1.0, themed(Role::Grid));
    painter.rect_stroke(map, 0.0, edge, StrokeKind::Outside);
}

/// Where the place `place` of a layer of `layer` pixels is on the map.
fn map_point(map: Rect, turn: Turn, layer: [f64; 2], place: [f64; 2]) -> Pos2 {
    let share = [0, 1].map(|axis| place[axis] / layer[axis] - 0.5);
    let [x, y] = turn.screen(share);
    map.center() + vec2(x as f32 * map.width(), y as f32 * map.height())
}

/// The place of a layer of `layer` pixels under the point `at` of the map.
pub(super) fn map_to_layer(map: Rect, turn: Turn, layer: [f64; 2], at: Pos2) -> [f64; 2] {
    let off = at - map.center();
    let share = turn.layer([
        f64::from(off.x / map.width()),
        f64::from(off.y / map.height()),
    ]);
    [0, 1].map(|axis| ((share[axis] + 0.5) * layer[axis]).clamp(0.0, layer[axis]))
}
