// SPDX-License-Identifier: AGPL-3.0-only
//! Measuring on the layer picture: the distance between two clicks and the width of the wall a
//! click is in.

use egui::{Align2, Color32, FontId, Painter, Stroke, Ui, vec2};
use vulcan_cmd::slice::LayerRuns;
use vulcan_cmd::{CommandDef, Registrar, RegistryError};

use super::{Frame, filters, read};
use crate::PanelContext;
use crate::shell_mod::command_id;
use crate::strings::{Strings, define_texts};

define_texts! {
    enum MeasureText {
        Measure => "preview.measure" = "Measure",
        MeasureHelp => "preview.measure_help"
            = "Click twice for a distance; one click in a piece shows its wall. Escape ends.",
        /// Placeholders: `length`.
        Distance => "preview.measured" = "{length} mm",
        /// Placeholders: `length`.
        Wall => "preview.measured_wall" = "Wall {length} mm",
    }
}

/// What the measuring lines are drawn in.
const COLOUR: Color32 = Color32::from_rgb(255, 220, 0);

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
        painter.circle_filled(from, 3.0, COLOUR);
        let told = match self.second {
            Some(second) => {
                let to = frame.at(second);
                painter.line_segment([from, to], Stroke::new(1.5, COLOUR));
                painter.circle_filled(to, 3.0, COLOUR);
                let length = format!("{:.2}", distance_mm(first, second, pixel_mm));
                Some((
                    to,
                    strings.format(MeasureText::Distance, &[("length", &length)]),
                ))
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
            let font = FontId::proportional(13.0);
            let galley = painter.layout_no_wrap(text, font, COLOUR);
            let area = Align2::LEFT_BOTTOM.anchor_size(at + vec2(6.0, -6.0), galley.size());
            painter.rect_filled(area.expand(3.0), 2.0, Color32::from_black_alpha(200));
            painter.galley(area.min, galley, COLOUR);
        }
    }
}

/// The distance between two places of a layer, millimetres.
pub(super) fn distance_mm(from: [f64; 2], to: [f64; 2], pixel_mm: [f64; 2]) -> f64 {
    let [across, down] = [0, 1].map(|axis| (to[axis] - from[axis]) * pixel_mm[axis]);
    across.hypot(down)
}

/// The width of the wall at `place`: the shorter of the lit stretches across and along through
/// its pixel, millimetres. None where the pixel is dark.
pub(super) fn wall_mm(
    runs: &LayerRuns,
    mirrored: bool,
    place: [f64; 2],
    pixel_mm: [f64; 2],
) -> Option<f64> {
    // Left of the layer or above it there is nothing.
    if place[0] < 0.0 || place[1] < 0.0 {
        return None;
    }
    let size = [runs.width(), runs.height()];
    let pixel = place.map(f64::floor);
    let stretch = |axis: usize| {
        let mut from = pixel;
        from[axis] = 0.0;
        let mut line = [1; 2];
        line[axis] = size[axis];
        let line = read(runs, mirrored, from, [1.0; 2], line);
        let at = pixel[axis] as usize;
        line.get(at).filter(|&&grey| grey > 0)?;
        let before = line[..at]
            .iter()
            .rev()
            .take_while(|&&grey| grey > 0)
            .count();
        let after = line[at..].iter().take_while(|&&grey| grey > 0).count();
        Some((before + after) as f64 * pixel_mm[axis])
    };
    Some(stretch(0)?.min(stretch(1)?))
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
