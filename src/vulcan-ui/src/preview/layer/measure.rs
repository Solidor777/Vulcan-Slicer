// SPDX-License-Identifier: AGPL-3.0-only
//! Measuring on the layer picture: the distance between two clicks and the width of the wall a
//! click is in.

use egui::{Align2, FontId, Painter, Pos2, Stroke, Ui, vec2};
use vulcan_cmd::slice::{LayerRuns, distance_mm, wall_mm};
use vulcan_cmd::{CommandDef, Registrar, RegistryError};

use super::{Frame, filters};
use crate::PanelContext;
use crate::shell_mod::command_id;
use crate::strings::{Strings, define_texts};
use crate::theme::{self, Role};

define_texts! {
    enum MeasureText {
        Measure => "preview.measure" = "Measure",
        MeasureHelp => "preview.measure_help"
            = "Click two places for the distance, or once in a piece to see how thick it is there. Escape ends.",
        /// Placeholders: `length`, `across`, `deep`, `angle`.
        Distance => "preview.measured"
            = "{length} mm\nAcross {across} mm, deep {deep} mm\nAngle {angle}°",
        /// Placeholders: `length`.
        Wall => "preview.measured_wall" = "Wall {length} mm",
    }
}

/// The places clicked, in pixels of the layer as the plate is seen from above.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Measure {
    first: Option<[f64; 2]>,
    second: Option<[f64; 2]>,
}

impl Measure {
    /// Takes a click at `place`: the second of a distance, or the first of a new one.
    pub(super) fn click(&mut self, place: [f64; 2]) {
        if self.first.is_some() && self.second.is_none() {
            self.second = Some(place);
        } else {
            *self = Measure {
                first: Some(place),
                second: None,
            };
        }
    }

    /// Draws what is measured on the layer `runs`, whose pixels are `pixel_mm`.
    pub(super) fn paint(
        self,
        painter: &Painter,
        frame: Frame,
        runs: &LayerRuns,
        pixel_mm: [f64; 2],
        strings: &Strings,
    ) {
        let Some(first) = self.first else {
            return;
        };
        let from = frame.at(first);
        let colour = theme::colour(painter.ctx(), Role::Measure);
        painter.circle_filled(from, 3.0, colour);
        let told = match self.second {
            Some(second) => {
                let to = frame.at(second);
                painter.line_segment([from, to], Stroke::new(1.5, colour));
                painter.circle_filled(to, 3.0, colour);
                let length = format!("{:.2}", distance_mm(first, second, pixel_mm));
                let [across, deep] =
                    [0, 1].map(|axis| (second[axis] - first[axis]).abs() * pixel_mm[axis]);
                // The angle to the across side, 0 to 90 degrees. Source: UVtools,
                // `Measure2DDetailText`.
                let angle = format!("{:.1}", deep.atan2(across).to_degrees());
                let [across, deep] = [across, deep].map(|side| format!("{side:.2}"));
                let args = [
                    ("length", length.as_str()),
                    ("across", &across),
                    ("deep", &deep),
                    ("angle", &angle),
                ];
                Some((to, strings.format(MeasureText::Distance, &args)))
            }
            None => wall_mm(runs, frame.part.mirrored, first, pixel_mm).map(|wall| {
                let length = format!("{wall:.2}");
                (
                    from,
                    strings.format(MeasureText::Wall, &[("length", &length)]),
                )
            }),
        };
        if let Some((at, text)) = told {
            tag(painter, at, text);
        }
    }
}

/// Writes `text`, a measured length, beside the place `at`.
pub(crate) fn tag(painter: &Painter, at: Pos2, text: String) {
    let font = FontId::proportional(13.0);
    let colour = theme::colour(painter.ctx(), Role::Measure);
    let galley = painter.layout_no_wrap(text, font, colour);
    let area = Align2::LEFT_BOTTOM.anchor_size(at + vec2(6.0, -6.0), galley.size());
    // Kept inside the picture, so that a place near its right or top edge is still read in full.
    let picture = painter.clip_rect();
    let left = (picture.right() - 3.0 - area.right()).min(0.0);
    let down = (picture.top() + 3.0 - area.top()).max(0.0);
    let area = area.translate(vec2(left, down));
    let plate = theme::colour(painter.ctx(), Role::Panel);
    painter.rect_filled(area.expand(3.0), 2.0, plate);
    painter.galley(area.min, galley, colour);
}

/// Registers `preview.measure`.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let label = crate::TextKey::english(MeasureText::Measure);
    let command = CommandDef::new(command_id("preview.measure"), label, |context, _| {
        filters::change(context.session(), |view| view.measuring = !view.measuring);
        Ok(())
    });
    registrar.command(command.internal())
}

/// The "Measure" button, lit while clicks measure.
pub(super) fn button(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    let on = cx.session().layer_view().measuring;
    let response = ui
        .add(egui::Button::new(cx.strings().text(MeasureText::Measure)).selected(on))
        .on_hover_text(cx.strings().text(MeasureText::MeasureHelp));
    if response.clicked() {
        cx.run_command(command_id("preview.measure"), Default::default(), None);
    }
}
