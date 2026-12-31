// SPDX-License-Identifier: AGPL-3.0-only
//! The cube in the top right corner of the view: it turns with the camera, a click on a face, an
//! edge or a corner looks from there, and under it stands the zoom.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align2, FontId, Pos2, Rect, Sense, Stroke, Ui};
use glam::{DVec2, DVec3};
use vulcan_cmd::{CommandDef, ParamValues, Registrar, RegistryError, Value};
use vulcan_graph::{ParamDef, ParamType};
use vulcan_render::Camera;

use super::bars::View3dText;
use super::section::schema;
use super::{Request, SIDES, Shared, command_id, lock, name};
use crate::PanelContext;
use crate::theme::{self, Role};

/// The side of the square the cube turns in, in points.
const SIZE: f32 = 80.0;
/// The room between the cube and the sides of the view, in points.
const MARGIN: f32 = 8.0;
/// The height of the line of the zoom, in points.
const ZOOM_LINE: f32 = 18.0;
/// Half the side of the middle of a face, as a share of half the face.
const MIDDLE: f64 = 0.6;
/// The points of one millimetre on a screen of 96 points an inch.
const POINTS_PER_MM: f64 = 96.0 / 25.4;

/// The area of the cube and the zoom in the view `rect`, which takes the pointer.
pub(super) fn area(rect: Rect) -> Rect {
    let size = egui::vec2(SIZE, SIZE + ZOOM_LINE);
    let corner = rect.right_top() + egui::vec2(-MARGIN - SIZE, MARGIN);
    Rect::from_min_size(corner, size)
}

/// A piece of a face that shows: the direction a click on it looks from, and its corners on the
/// screen, clockwise.
struct Cell {
    from: DVec3,
    corners: [Pos2; 4],
}

/// Whether `at` is inside the convex outline `corners`, given clockwise on the screen.
fn inside(corners: &[Pos2; 4], at: Pos2) -> bool {
    (0..4).all(|index| {
        let (from, to) = (corners[index], corners[(index + 1) % 4]);
        let (edge, out) = (to - from, at - from);
        edge.x * out.y - edge.y * out.x >= 0.0
    })
}

/// The pieces of the cube that show to `camera`, around the point `centre` of the screen: nine a
/// face, of which the outer ones belong to an edge or a corner.
fn cells(camera: &Camera, centre: Pos2) -> Vec<Cell> {
    let forward = (camera.target - camera.eye).normalize();
    let right = forward.cross(camera.up).normalize();
    let up = right.cross(forward);
    // The cube's longest diagonal fits the square.
    let scale = f64::from(SIZE) / 2.0 / 3.0_f64.sqrt();
    let screen = |point: DVec3| {
        let [x, y] = [point.dot(right), -point.dot(up)].map(|part| (part * scale) as f32);
        centre + egui::vec2(x, y)
    };
    let bounds = [-1.0, -MIDDLE, MIDDLE, 1.0];
    let axes = [DVec3::X, DVec3::Y, DVec3::Z];
    let mut cells = Vec::new();
    for axis in 0..3 {
        for sign in [-1.0, 1.0] {
            let normal = axes[axis] * sign;
            if normal.dot(forward) > -1e-6 {
                continue;
            }
            // `across`, `along` and the normal are right-handed.
            let across = axes[(axis + 1) % 3] * sign;
            let along = axes[(axis + 2) % 3];
            for i in 0..3 {
                for j in 0..3 {
                    let at = |a: usize, b: usize| {
                        screen(normal + across * bounds[a] + along * bounds[b])
                    };
                    let step = |index: usize| index as f64 - 1.0;
                    cells.push(Cell {
                        from: normal + across * step(i) + along * step(j),
                        corners: [at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)],
                    });
                }
            }
        }
    }
    cells
}

/// The side camera that looks from `from`, a face of the cube. Front looks from below on Y.
fn side_of(from: DVec3) -> Option<&'static str> {
    [
        (DVec3::Z, "top"),
        (DVec3::NEG_Z, "bottom"),
        (DVec3::NEG_Y, "front"),
        (DVec3::Y, "back"),
        (DVec3::NEG_X, "left"),
        (DVec3::X, "right"),
    ]
    .into_iter()
    .find(|(face, _)| *face == from)
    .map(|(_, id)| id)
}

/// The text of the side camera with the choice id `id`.
fn side_text(id: &str) -> Option<View3dText> {
    SIDES
        .iter()
        .find(|(camera, _)| camera.id() == id)
        .map(|&(_, text)| text)
}

/// Where on the screen of the view `rect` the face that looks from `from` has its middle.
#[cfg(test)]
pub(super) fn face_at(camera: &Camera, rect: Rect, from: DVec3) -> Option<Pos2> {
    let centre = area(rect).min + egui::Vec2::splat(SIZE / 2.0);
    let cell = cells(camera, centre)
        .into_iter()
        .find(|cell| cell.from == from)?;
    let sum = cell
        .corners
        .iter()
        .fold(egui::Vec2::ZERO, |sum, at| sum + at.to_vec2());
    Some((sum / 4.0).to_pos2())
}

/// Draws the cube and the zoom of `camera` in the view `rect`, and looks where a click says.
pub(super) fn show(ui: &mut Ui, cx: &mut PanelContext<'_>, camera: &Camera, rect: Rect) {
    let area = area(rect);
    let square = Rect::from_min_size(area.min, egui::Vec2::splat(SIZE));
    let id = ui.scope_id().with("view3d.cube");
    let response = ui.interact(square, id, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let cells = cells(camera, square.center());
    let pointed = response
        .hover_pos()
        .and_then(|at| cells.iter().find(|cell| inside(&cell.corners, at)))
        .map(|cell| cell.from);
    let visuals = ui.visuals();
    let (fill, lit) = (visuals.widgets.inactive.bg_fill, visuals.selection.bg_fill);
    let (line, ink) = (visuals.weak_text_color(), visuals.strong_text_color());
    for cell in &cells {
        let colour = if pointed == Some(cell.from) {
            lit
        } else {
            fill
        };
        let outline = Stroke::new(0.5, line);
        painter.add(egui::Shape::convex_polygon(
            cell.corners.to_vec(),
            colour,
            outline,
        ));
    }
    for cell in &cells {
        // The middle of a face carries its name.
        let Some(text) = side_of(cell.from).and_then(side_text) else {
            continue;
        };
        let sum = cell
            .corners
            .iter()
            .fold(egui::Vec2::ZERO, |sum, at| sum + at.to_vec2());
        let size = cell.corners[0].distance(cell.corners[2]);
        // A face seen almost edge on has no room for its name. Seen from a corner of the cube the
        // shorter diagonal is 22 points.
        if size > 18.0 && cell.corners[1].distance(cell.corners[3]) > 18.0 {
            painter.text(
                (sum / 4.0).to_pos2(),
                Align2::CENTER_CENTER,
                cx.strings().text(text),
                FontId::proportional(9.0),
                ink,
            );
        }
    }
    if let Some(from) = pointed {
        let sides = [DVec3::Z * from.z, DVec3::Y * from.y, DVec3::X * from.x];
        let names: Vec<&str> = sides
            .into_iter()
            .filter_map(side_of)
            .filter_map(side_text)
            .map(|text| cx.strings().text(text))
            .collect();
        let names = names.join(", ");
        let help = cx
            .strings()
            .format(View3dText::CubeHelp, &[("side", &names)]);
        if response.clicked() {
            look_from(cx, from);
        }
        response.on_hover_text_at_pointer(help);
    }

    // The zoom: how long one millimetre at the target's depth is on the screen.
    let viewport = DVec2::new(rect.width().into(), rect.height().into());
    let points = 1.0 / camera.pixel_size_at(camera.target, viewport);
    let percent = format!("{:.0}", 100.0 * points / POINTS_PER_MM);
    let words = cx
        .strings()
        .format(View3dText::Zoom, &[("percent", &percent)]);
    let line = Rect::from_min_max(egui::pos2(area.left(), square.bottom()), area.max);
    let ink = theme::colour(ui.ctx(), Role::Text);
    let galley = painter.layout_no_wrap(words, FontId::proportional(12.0), ink);
    let at = Align2::CENTER_CENTER.anchor_size(line.center(), galley.size());
    painter.rect_filled(at.expand(2.0), 3.0, theme::veil(ui.ctx(), Role::Panel, 180));
    painter.galley(at.min, galley, ink);
    let id = ui.scope_id().with("view3d.zoom");
    ui.interact(line, id, Sense::click_and_drag())
        .on_hover_text(cx.strings().text(View3dText::ZoomHelp));
}

/// Looks from `from`: a face by `view.side`, an edge or a corner by `view.look_from`.
fn look_from(cx: &mut PanelContext<'_>, from: DVec3) {
    let (command, setting) = match side_of(from) {
        Some(side) => ("view.side", ("side", Value::Choice(side.to_owned()))),
        None => ("view.look_from", ("from", Value::Point3(from))),
    };
    let values = ParamValues::from([(name(setting.0), setting.1)]);
    cx.run_command(command_id(command), values, None);
}

/// Registers `view.look_from`.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), RegistryError> {
    let shared = Arc::clone(shared);
    let id = command_id("view.look_from");
    let command = CommandDef::new(id, "Look from direction", move |_, params| {
        if let Some(&Value::Point3(from)) = params.get(&name("from"))
            && let Some(from) = from.try_normalize()
        {
            lock(&shared).requests.push(Request::From(from));
        }
        Ok(())
    });
    let from = ParamDef {
        name: name("from"),
        label: "From".to_owned(),
        help: "The direction from the models to the eye.".to_owned(),
        ty: ParamType::Point3,
        default: None,
    };
    registrar.command(command.with_params(schema(vec![from])).internal())
}
