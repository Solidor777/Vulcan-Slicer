// SPDX-License-Identifier: AGPL-3.0-only
//! Lay on face in the picture: the flat areas of the selected model light up, and a click on one
//! lays the model on it.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use eframe::egui::{Painter, Pos2, Rect, Shape, Stroke};
use glam::{DAffine3, DMat3, DVec2, DVec3};
use vulcan_cmd::{ParamValues, Value};
use vulcan_geom::Mesh;
use vulcan_geom::hull::{FlatArea, flat_areas};
use vulcan_graph::{ObjectId, scene};
use vulcan_render::Camera;

use super::scene::Model;
use super::{command_id, name};
use crate::PanelContext;
use crate::theme::{self, Role};

/// The areas of one mesh of a model under one shape, which is the placement without its shift.
struct Held {
    mesh: Weak<Mesh>,
    shape: DMat3,
    areas: Arc<Vec<FlatArea>>,
}

/// The flat areas found so far, by model and mesh address.
#[derive(Default)]
pub(super) struct Areas {
    held: HashMap<(ObjectId, usize), Held>,
}

/// One area as the camera sees it.
pub(super) struct Seen {
    /// The unit normal out of the model, in world coordinates.
    pub(super) normal: DVec3,
    /// The middle of the area, in world coordinates.
    pub(super) middle: DVec3,
    /// The outline on the screen.
    outline: Vec<Pos2>,
    /// How far the middle of the outline is from the eye.
    depth: f64,
}

impl Areas {
    /// The areas of `model` that face the camera, and whether a hull is still being worked out.
    pub(super) fn seen(
        &mut self,
        cx: &PanelContext<'_>,
        model: &Model,
        camera: &Camera,
        rect: Rect,
    ) -> (Vec<Seen>, bool) {
        self.held.retain(|_, held| held.mesh.strong_count() > 0);
        let viewport = DVec2::new(rect.width().into(), rect.height().into());
        let forward = (camera.target - camera.eye).normalize();
        let perspective = matches!(
            camera.projection,
            vulcan_geom::view::Projection::Perspective { .. }
        );
        let mut seen = Vec::new();
        let mut waiting = false;
        for (mesh, placement) in &model.parts[..model.own] {
            let key = (model.id, Arc::as_ptr(mesh).addr());
            let shape = placement.matrix3;
            if self.held.get(&key).is_none_or(|held| held.shape != shape) {
                let Some(facts) = cx.mesh_facts(mesh) else {
                    waiting = true;
                    continue;
                };
                let turned = DAffine3::from_mat3(shape);
                let held = Held {
                    mesh: Arc::downgrade(mesh),
                    shape,
                    areas: Arc::new(flat_areas(&facts.hull, &turned)),
                };
                self.held.insert(key, held);
            }
            for area in self.held[&key].areas.iter() {
                let shift = placement.translation;
                let middle = area.outline.iter().sum::<DVec3>() / area.outline.len() as f64 + shift;
                let sight = if perspective {
                    middle - camera.eye
                } else {
                    forward
                };
                if area.normal.dot(sight) >= 0.0 {
                    continue;
                }
                let outline: Option<Vec<Pos2>> = area
                    .outline
                    .iter()
                    .map(|&point| {
                        let at = camera.project(point + shift, viewport)?;
                        Some(rect.min + eframe::egui::vec2(at.x as f32, at.y as f32))
                    })
                    .collect();
                if let Some(outline) = outline {
                    seen.push(Seen {
                        normal: area.normal,
                        middle,
                        outline,
                        depth: (middle - camera.eye).dot(forward),
                    });
                }
            }
        }
        (seen, waiting)
    }
}

/// Whether `point` lies in the convex polygon `outline`.
fn inside(outline: &[Pos2], point: Pos2) -> bool {
    let next = outline.iter().cycle().skip(1);
    let mut sides = outline.iter().zip(next).map(|(&a, &b)| {
        let (edge, to) = (b - a, point - a);
        edge.x * to.y - edge.y * to.x
    });
    let (mut left, mut right) = (false, false);
    sides.all(|side| {
        left |= side > 0.0;
        right |= side < 0.0;
        !(left && right)
    })
}

/// The number of the nearest area under `point`.
pub(super) fn under(seen: &[Seen], point: Pos2) -> Option<usize> {
    seen.iter()
        .enumerate()
        .filter(|(_, area)| inside(&area.outline, point))
        .min_by(|a, b| a.1.depth.total_cmp(&b.1.depth))
        .map(|(index, _)| index)
}

/// Lights the areas up, the one numbered `hovered` brighter.
pub(super) fn paint(painter: &Painter, seen: &[Seen], hovered: Option<usize>) {
    let ctx = painter.ctx();
    for (index, area) in seen.iter().enumerate() {
        let (alpha, width) = if hovered == Some(index) {
            (170, 2.0)
        } else {
            (70, 1.0)
        };
        let fill = theme::veil(ctx, Role::Face, alpha);
        let line = Stroke::new(width, theme::colour(ctx, Role::Face));
        painter.add(Shape::convex_polygon(area.outline.clone(), fill, line));
    }
}

/// Lays `model` on the area whose normal in the world is `normal`.
pub(super) fn lay(cx: &mut PanelContext<'_>, model: ObjectId, normal: DVec3) {
    let session = cx.session();
    let frames = cx.evaluator().frames();
    let steps = scene::steps_of(session.editor().document(), model);
    let next = session
        .shown()
        .get(&model)
        .and_then(|&shown| steps.iter().skip_while(|&&step| step != shown).nth(1));
    let frame = next.map_or_else(|| frames.end(model), |&next| frames.before(model, next));
    // The command takes the direction in the model's coordinates, and turns it into the world
    // with the inverse transpose, which this undoes.
    let direction = frame.matrix3.transpose() * normal;
    let values = ParamValues::from([
        (name("object"), Value::Ref(Some(model))),
        (name("direction"), Value::Point3(direction)),
    ]);
    cx.run_command(command_id("object.lay_flat"), values, None);
}
