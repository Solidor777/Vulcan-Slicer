// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! What the view tells about the models over the picture: the box round them with its sizes, and
//! where their weight falls. The colours and sizes of the box and of the balance mark are those of
//! UVtools `LayerModel3DView`.

use std::f64::consts::TAU;

use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, vec2};
use glam::{DVec2, DVec3};
use vulcan_cmd::Balance;
use vulcan_geom::Box3;
use vulcan_render::Camera;

use super::bars::View3dText;
use super::view::{TAG_FONT, TAG_ROOM};
use crate::strings::Strings;
use crate::theme::{self, Role};

/// The opacity of the edges of the box, faint, since they also show through walls.
const BOX_ALPHA: u8 = 110;
/// How far the cross at the middle of the weight reaches each way, millimetres.
const CROSS_MM: f64 = 7.0;
/// The radius of the circle where the line from the middle meets the plate, millimetres.
const FOOT_MM: f64 = 3.5;
/// The straight pieces that draw the circle.
const PIECES: u32 = 32;

#[cfg(test)]
mod tests;

/// What the words at the balance mark say beside the verdict, and what they keep clear of.
pub(super) struct Said {
    /// What the model touches the plate with in the last slice, mm^2.
    pub(super) contact_mm2: Option<f64>,
    /// The name of the model told of, where several stand on the plate.
    pub(super) model: Option<String>,
    /// The contact is of a slice the plate has changed since.
    pub(super) old: bool,
    /// Where the legend of the colours lies.
    pub(super) keep_off: Option<Rect>,
}

/// The place for words that would go at `area`: left of `keep_off` where they would lie under it.
fn clear_of(area: Rect, keep_off: Option<Rect>) -> Rect {
    match keep_off.filter(|taken| taken.intersects(area)) {
        Some(taken) => area.translate(vec2(taken.left() - area.right(), 0.0)),
        None => area,
    }
}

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
        let colour = theme::veil(self.painter.ctx(), Role::Text, BOX_ALPHA);
        let (min, max) = (around.min, around.max);
        let sides = [min.truncate(), max.truncate()];
        self.rectangle(sides, min.z, colour);
        self.rectangle(sides, max.z, colour);
        for corner in [
            sides[0],
            DVec2::new(max.x, min.y),
            sides[1],
            DVec2::new(min.x, max.y),
        ] {
            self.line([corner.extend(min.z), corner.extend(max.z)], colour);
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
    /// the box round what touches the plate, with the verdict in words beside the cross.
    /// `contact_mm2` is the area of the first layer of the last slice. `label` writes the words
    /// at a place and answers where they are; answers that and the words.
    pub(super) fn balance(
        &self,
        balance: &Balance,
        said: Said,
        strings: &Strings,
        label: impl Fn(Pos2, Align2, &str) -> Rect,
    ) -> Option<(Rect, String)> {
        let role = if balance.stable {
            Role::Stable
        } else {
            Role::Unstable
        };
        let colour = theme::colour(self.painter.ctx(), role);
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
        let verdict = strings.text(if balance.stable {
            View3dText::Stable
        } else {
            View3dText::Tipping
        });
        let mut words = verdict.to_owned();
        if let Some(area) = said.contact_mm2 {
            let area = format!("{area:.0}");
            let args = [("verdict", verdict), ("area", area.as_str())];
            words = strings.format(View3dText::VerdictArea, &args);
        }
        if let Some(model) = &said.model {
            let args = [("model", model.as_str()), ("words", &words)];
            words = strings.format(View3dText::OfModel, &args);
        }
        if said.old {
            words = strings.format(View3dText::OldValue, &[("value", &words)]);
        }
        let at = self.at(middle + DVec3::X * CROSS_MM)? + vec2(4.0, 0.0);
        let font = FontId::proportional(TAG_FONT);
        let galley = self
            .painter
            .layout_no_wrap(words.clone(), font, Color32::WHITE);
        let size = galley.size();
        let wanted = Align2::LEFT_CENTER.anchor_size(at, size).expand(TAG_ROOM);
        let moved = clear_of(wanted, said.keep_off).left() - wanted.left();
        let area = label(at + vec2(moved, 0.0), Align2::LEFT_CENTER, &words);
        Some((area, words))
    }
}
