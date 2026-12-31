// SPDX-License-Identifier: AGPL-3.0-only
//! Measuring in the view: the distance between two places on the surface and its parts along
//! the three axes.

use eframe::egui::{Painter, Rect, Stroke};
use glam::{DVec2, DVec3};
use vulcan_render::Camera;

use super::bars::View3dText;
use crate::Strings;
use crate::preview::measure_tag;
use crate::theme::{self, Role};

/// The places measured between, in world millimetres.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Measure {
    /// The number of the project the places are in.
    project: u64,
    pub(super) first: Option<DVec3>,
    pub(super) second: Option<DVec3>,
}

/// The distance from `from` to `to` and its parts along x, y and z, millimetres, as they are
/// told: each with two decimals and under the name the texts give it.
pub(super) fn told(from: DVec3, to: DVec3) -> [(&'static str, String); 4] {
    let parts = (to - from).abs();
    [
        ("length", from.distance(to)),
        ("x", parts.x),
        ("y", parts.y),
        ("z", parts.z),
    ]
    .map(|(name, value)| (name, format!("{value:.2}")))
}

impl Measure {
    /// Takes a click at `place` of project `project`: the second of a distance, or the first of
    /// a new one.
    pub(super) fn click(&mut self, project: u64, place: DVec3) {
        if self.project == project && self.first.is_some() && self.second.is_none() {
            self.second = Some(place);
        } else {
            *self = Measure {
                project,
                first: Some(place),
                second: None,
            };
        }
    }

    /// Whether a place of project `project` has been taken.
    pub(super) fn begun(&self, project: u64) -> bool {
        self.project == project && self.first.is_some()
    }

    /// The distance between two places of project `project`.
    pub(super) fn between(project: u64, first: DVec3, second: DVec3) -> Measure {
        Measure {
            project,
            first: Some(first),
            second: Some(second),
        }
    }

    /// Draws what is measured in project `project`, seen by `camera` in `rect`.
    pub(super) fn paint(
        &self,
        project: u64,
        painter: &Painter,
        camera: &Camera,
        rect: Rect,
        strings: &Strings,
    ) {
        if self.project != project {
            return;
        }
        let viewport = DVec2::new(rect.width().into(), rect.height().into());
        let on_screen = |place: DVec3| {
            let at = camera.project(place, viewport)?;
            Some(rect.min + eframe::egui::vec2(at.x as f32, at.y as f32))
        };
        let Some(from) = self.first.and_then(on_screen) else {
            return;
        };
        let colour = theme::colour(painter.ctx(), Role::Measure);
        painter.circle_filled(from, 3.0, colour);
        if let (Some(first), Some(second)) = (self.first, self.second)
            && let Some(to) = on_screen(second)
        {
            painter.line_segment([from, to], Stroke::new(1.5, colour));
            painter.circle_filled(to, 3.0, colour);
            let told = told(first, second);
            let args = told.each_ref().map(|(name, value)| (*name, value.as_str()));
            measure_tag(painter, to, strings.format(View3dText::Measured, &args));
        }
    }
}
