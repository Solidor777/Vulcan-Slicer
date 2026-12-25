// SPDX-License-Identifier: AGPL-3.0-only
//! The painting of nodes and wires.

use egui::epaint::CubicBezierShape;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};

use super::level::{Node, Shape as NodeShape, Status};
use crate::Icon;
use crate::icons::ICON_FAMILY;

/// The size of a node without its name, in graph units.
pub(super) const NODE: egui::Vec2 = egui::vec2(72.0, 26.0);
/// The width of each switch at the sides of a node, in graph units.
pub(super) const SWITCH: f32 = 13.0;
/// The space between a node and its name, in graph units.
const NAME_GAP: f32 = 8.0;
/// The room kept for the name and the facts beside a node, at least and at most, in graph units.
const LABEL_WIDTH: (f32, f32) = (170.0, 260.0);
/// How far the top corners of a group stand out beyond the node, in graph units.
const GROUP_WING: f32 = 7.0;
const NAME_SIZE: f32 = 13.0;
const FACTS_SIZE: f32 = 11.0;

const BODY: Color32 = Color32::from_gray(190);
const INK: Color32 = Color32::from_gray(35);
const ON: Color32 = Color32::from_rgb(150, 220, 40);
pub(super) const SHOWN: Color32 = Color32::from_rgb(40, 150, 255);
pub(super) const ALLOWED: Color32 = Color32::from_rgb(110, 200, 80);
const PORT: Color32 = Color32::from_gray(150);

const SNOWFLAKE: Icon = Icon('\u{f2dc}');
const WARNING: Icon = Icon('\u{f071}');
const FAILED: Icon = Icon('\u{f06a}');
const FILE: Icon = Icon('\u{f15b}');
const LAYERS: Icon = Icon('\u{f5fd}');
const GROUP: Icon = Icon('\u{f247}');
const PLATE: Icon = Icon('\u{f0c8}');
const LINK: Icon = Icon('\u{f0c1}');

/// The room the name and facts of `node` take beside it, in graph units.
pub(super) fn label_width(ui: &egui::Ui, node: &Node) -> f64 {
    let font = FontId::proportional(NAME_SIZE);
    let name = ui.painter().layout_no_wrap(node.name.clone(), font, INK);
    f64::from(NAME_GAP + name.size().x.clamp(LABEL_WIDTH.0, LABEL_WIDTH.1))
}

/// The point where the wire of input `index` of `count` ends.
pub(super) fn input_port(rect: Rect, index: usize, count: usize) -> Pos2 {
    let share = (index as f32 + 1.0) / (count as f32 + 1.0);
    Pos2::new(rect.left() + rect.width() * share, rect.top())
}

/// The points of a wire from `from` down to `to`.
pub(super) fn curve(from: Pos2, to: Pos2, zoom: f32) -> CubicBezierShape {
    let bend = ((to.y - from.y).abs() / 2.0).max(16.0 * zoom);
    let points = [
        from,
        from + egui::vec2(0.0, bend),
        to - egui::vec2(0.0, bend),
        to,
    ];
    CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, Stroke::NONE)
}

/// How far `point` is from the wire.
pub(super) fn distance(wire: &CubicBezierShape, point: Pos2) -> f32 {
    let points = wire.flatten(Some(1.0));
    points
        .windows(2)
        .map(|pair| {
            let along = pair[1] - pair[0];
            let length = along.length_sq().max(f32::EPSILON);
            let share = ((point - pair[0]).dot(along) / length).clamp(0.0, 1.0);
            point.distance(pair[0] + along * share)
        })
        .fold(f32::INFINITY, f32::min)
}

pub(super) fn wire(painter: &Painter, from: Pos2, to: Pos2, zoom: f32, stroke: Stroke) {
    let mut shape = curve(from, to, zoom);
    shape.stroke = stroke.into();
    painter.add(shape);
}

pub(super) fn port(painter: &Painter, at: Pos2, zoom: f32) {
    painter.circle_filled(at, 3.5 * zoom, PORT);
}

fn icon(painter: &Painter, at: Pos2, icon: Icon, size: f32, colour: Color32) {
    let font = FontId::new(size, FontFamily::Name(ICON_FAMILY.into()));
    painter.text(at, Align2::CENTER_CENTER, icon.0, font, colour);
}

/// Text in one row, cut short with an ellipsis when it is wider than `width`.
fn row(painter: &Painter, at: Pos2, text: &str, size: f32, width: f32, colour: Color32) {
    let font = FontId::proportional(size);
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap = TextWrapping::truncate_at_width(width);
    let galley = painter.layout_job(job);
    painter.galley(at, galley, colour);
}

/// The outline of the node: a rectangle, or for a group a shape whose sides slant out to a
/// wider top.
fn outline(node: &Node, rect: Rect, zoom: f32) -> Vec<Pos2> {
    let wing = match node.shape {
        NodeShape::Group => egui::vec2(GROUP_WING * zoom, 0.0),
        _ => Vec2::ZERO,
    };
    vec![
        rect.left_top() - wing,
        rect.right_top() + wing,
        rect.right_bottom(),
        rect.left_bottom(),
    ]
}

/// How one node looks this frame.
pub(super) struct Look {
    pub(super) zoom: f32,
    pub(super) selected: bool,
    /// Whether it has been running long enough to say so.
    pub(super) busy: bool,
    /// The time, which turns the spinner.
    pub(super) time: f64,
}

/// Paints `node` in `rect`, with its name beside it.
pub(super) fn node(ui: &egui::Ui, painter: &Painter, node: &Node, rect: Rect, look: &Look) {
    let zoom = look.zoom;
    let visuals = ui.visuals();
    if node.shown {
        let ring = Stroke::new(3.0 * zoom, SHOWN);
        painter.circle_stroke(rect.center(), rect.width() * 0.62, ring);
    }
    if node.shape == NodeShape::Fold {
        let under = rect.translate(egui::vec2(4.0, 4.0) * zoom);
        painter.rect_filled(under, 3.0 * zoom, PORT);
    }
    let fill = Color32::from_hex(&node.colour).unwrap_or(BODY);
    let off = node.on == Some(false);
    let fill = if off { fill.gamma_multiply(0.45) } else { fill };
    let points = outline(node, rect, zoom);
    painter.add(Shape::convex_polygon(points.clone(), fill, Stroke::NONE));

    // The switches: dark when off, lit when on.
    let side = SWITCH * zoom;
    let left = Rect::from_min_size(rect.min, egui::vec2(side, rect.height()));
    let right = Rect::from_min_max(egui::pos2(rect.right() - side, rect.top()), rect.max);
    let switch = |area: Rect, lit: bool, colour: Color32| {
        let colour = if lit { colour } else { Color32::from_gray(120) };
        painter.rect_filled(area.shrink(2.0 * zoom), 1.0, colour);
    };
    if let Some(on) = node.on {
        switch(left, on, ON);
    }
    if node.shape == NodeShape::Step || node.shown {
        switch(right, node.shown, SHOWN);
    }

    if off {
        let dashed = Stroke::new(1.0, visuals.text_color());
        let mut closed = points.clone();
        closed.push(points[0]);
        painter.extend(Shape::dashed_line(&closed, dashed, 4.0 * zoom, 3.0 * zoom));
    }
    if look.selected {
        let stroke = Stroke::new(2.0, visuals.selection.stroke.color);
        let around = rect.expand(3.0 * zoom);
        painter.rect_stroke(around, 4.0 * zoom, stroke, StrokeKind::Outside);
    }

    let glyph = match node.shape {
        NodeShape::Model | NodeShape::OnPlate => Icon::CUBE,
        NodeShape::Plate => PLATE,
        NodeShape::Slice => LAYERS,
        NodeShape::Group => GROUP,
        NodeShape::Fold => LAYERS,
        NodeShape::Step if node.import => FILE,
        NodeShape::Step => Icon::UP_DOWN_LEFT_RIGHT,
    };
    if look.busy {
        let start = look.time as f32 * 6.0;
        let arc: Vec<Pos2> = (0..=12)
            .map(|step| start + step as f32 * 0.35)
            .map(|angle| rect.center() + egui::Vec2::angled(angle) * 8.0 * zoom)
            .collect();
        painter.add(Shape::line(arc, Stroke::new(2.0 * zoom, INK)));
    } else {
        icon(painter, rect.center(), glyph, 13.0 * zoom, INK);
    }
    if node.shared {
        let at = rect.center() - egui::vec2(16.0, 0.0) * zoom;
        icon(painter, at, LINK, 11.0 * zoom, INK);
    }
    if node.frozen {
        let at = rect.center() + egui::vec2(16.0, 0.0) * zoom;
        icon(painter, at, SNOWFLAKE, 11.0 * zoom, INK);
    }

    let name_at = egui::pos2(rect.right() + NAME_GAP * zoom, rect.top() - 2.0 * zoom);
    let width = LABEL_WIDTH.1 * zoom;
    let strong = visuals.strong_text_color();
    row(
        painter,
        name_at,
        &node.name,
        NAME_SIZE * zoom,
        width,
        strong,
    );
    let mut facts_at = name_at + egui::vec2(0.0, 17.0 * zoom);
    let mark = match node.status {
        Status::Failed => Some((FAILED, visuals.error_fg_color)),
        _ if node.warned => Some((WARNING, visuals.warn_fg_color)),
        _ => None,
    };
    if let Some((mark, colour)) = mark {
        let at = facts_at + egui::vec2(6.0, 7.0) * zoom;
        icon(painter, at, mark, 11.0 * zoom, colour);
        facts_at.x += 16.0 * zoom;
    }
    let weak = visuals.weak_text_color();
    row(
        painter,
        facts_at,
        &node.facts,
        FACTS_SIZE * zoom,
        width,
        weak,
    );
}
