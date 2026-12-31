// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! What the view tells about the models over the picture: the box round them with its sizes, and
//! where their weight falls. The colours and sizes of the box and of the balance mark are those of
//! UVtools `LayerModel3DView`.

use std::f64::consts::TAU;

use eframe::egui::{Align2, Color32, Painter, Pos2, Rect, Stroke, vec2};
use glam::{DVec2, DVec3};
use vulcan_cmd::Balance;
use vulcan_geom::Box3;
use vulcan_render::Camera;

use super::bars::View3dText;
use crate::strings::Strings;

/// The colour of the edges of the box, faint, since they also show through walls.
const BOX: Color32 = Color32::from_rgba_premultiplied(110, 110, 110, 110);
/// The colours of the balance mark while the print is stable and while it is not.
pub(super) const STABLE: Color32 = Color32::from_rgb(255, 255, 0);
pub(super) const UNSTABLE: Color32 = Color32::from_rgb(255, 60, 60);
/// How far the cross at the middle of the weight reaches each way, millimetres.
const CROSS_MM: f64 = 7.0;
/// The radius of the circle where the line from the middle meets the plate, millimetres.
const FOOT_MM: f64 = 3.5;
/// The straight pieces that draw the circle.
const PIECES: u32 = 32;

/// Where the facts are drawn.
pub(super) struct Over<'a> {
    pub(super) painter: &'a Painter,
    pub(super) camera: &'a Camera,
    pub(super) rect: Rect,
}

impl Over<'_> {
    /// Where the world point `point` shows; none behind the camera.
    fn at(&self, point: DVec3) -> Option<Pos2> {
        let viewport = DVec2::new(self.rect.width().into(), self.rect.height().into());
        let at = self.camera.project(point, viewport)?;
        Some(self.rect.min + vec2(at.x as f32, at.y as f32))
    }

    fn line(&self, [from, to]: [DVec3; 2], colour: Color32) {
        if let (Some(from), Some(to)) = (self.at(from), self.at(to)) {
            self.painter
                .line_segment([from, to], Stroke::new(1.5, colour));
        }
    }

    /// The edges of the level rectangle from `min` to `max` at the height `z`.
    fn rectangle(&self, [min, max]: [DVec2; 2], z: f64, colour: Color32) {
        let corners = [min, DVec2::new(max.x, min.y), max, DVec2::new(min.x, max.y)];
        for (at, &corner) in corners.iter().enumerate() {
            let next = corners[(at + 1) % corners.len()];
            self.line([corner.extend(z), next.extend(z)], colour);
        }
    }

    /// The edges of `around` and its width, depth and height at three edges on the sides that
    /// face the viewer. `label` writes one of them at a place.
    pub(super) fn sizes(
        &self,
        around: Box3,
        strings: &Strings,
        label: impl Fn(Pos2, Align2, &str),
    ) {
        let (min, max) = (around.min, around.max);
        let sides = [min.truncate(), max.truncate()];
        self.rectangle(sides, min.z, BOX);
        self.rectangle(sides, max.z, BOX);
        for corner in [
            sides[0],
            DVec2::new(max.x, min.y),
            sides[1],
            DVec2::new(min.x, max.y),
        ] {
            self.line([corner.extend(min.z), corner.extend(max.z)], BOX);
        }
        let middle = DVec2::new(self.rect.width().into(), self.rect.height().into()) / 2.0;
        let toward = -self.camera.ray(middle, middle * 2.0).dir;
        let [near_x, far_x] = if toward.x < 0.0 {
            [min.x, max.x]
        } else {
            [max.x, min.x]
        };
        let [near_y, far_y] = if toward.y < 0.0 {
            [min.y, max.y]
        } else {
            [max.y, min.y]
        };
        let centre = around.centre();
        let size = around.size();
        // The upright edge is one of the outline, so that it meets neither of the other two.
        let upright = if toward.x.abs() < toward.y.abs() {
            DVec3::new(far_x, near_y, centre.z)
        } else {
            DVec3::new(near_x, far_y, centre.z)
        };
        for (length, place) in [
            (size.x, DVec3::new(centre.x, near_y, min.z)),
            (size.y, DVec3::new(near_x, centre.y, min.z)),
            (size.z, upright),
        ] {
            if let Some(at) = self.at(place) {
                let length = format!("{length:.2}");
                let words = strings.format(View3dText::Length, &[("length", &length)]);
                label(at, Align2::CENTER_CENTER, &words);
            }
        }
    }

    /// A cross at the middle of the weight, a line from it to the plate with a circle there, and
    /// the box round what touches the plate.
    pub(super) fn balance(&self, balance: &Balance) {
        let colour = if balance.stable { STABLE } else { UNSTABLE };
        let middle = balance.middle;
        for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
            let arm = axis * CROSS_MM;
            self.line([middle - arm, middle + arm], colour);
        }
        let foot = middle.truncate();
        self.line([middle, foot.extend(0.0)], colour);
        let round = |piece: u32| {
            let angle = TAU * f64::from(piece) / f64::from(PIECES);
            (foot + DVec2::from_angle(angle) * FOOT_MM).extend(0.0)
        };
        for piece in 0..PIECES {
            self.line([round(piece), round(piece + 1)], colour);
        }
        self.rectangle(balance.contact, 0.0, colour);
    }
}
