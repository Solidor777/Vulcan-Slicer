// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The Peel panel: a graph of one value of every layer of the last slice, from the lowest up.
//!
//! The marks for a fast and a short lift and the colours of the five levels are translated from
//! UVtools (AGPL-3.0).

#[cfg(test)]
mod tests;

use std::ops::Range;

use egui::{Align2, FontId, Key, Modifiers, Pos2, Rect, Sense, Shape, Stroke};
use vulcan_cmd::plate::{machine, print_settings};
use vulcan_cmd::slice::{SliceInfo, SliceState};
use vulcan_cmd::{
    Changes, IssueKind, IssueSize, LayerFigure, PeelValue, RiskLevel, changes, risk_level,
    states_movement,
};
use vulcan_graph::{Document, ObjectId, Value, built_in_name as name};

use super::round_step;
use super::summary::{SummaryText, TimeLeft, grouped, state_line};
use crate::lists::issues::size_text;
use crate::panel_context::{follow_focus, plate_of};
use crate::shell_mod::command_id;
use crate::strings::{Strings, define_texts};
use crate::theme::{self, Role};
use crate::view3d::View3dText;
use crate::{PanelContext, PanelView};

define_texts! {
    pub(crate) enum PeelText {
        Show => "peel.show" = "Show",
        ShowHelp => "peel.show_help"
            = "What the graph draws. Points near your printer's limit for Peel, or else near this print's highest, stand out.",
        Pull => "peel.pull" = "Peel",
        Area => "peel.area" = "Area",
        AreaHelp => "peel.area_help" = "How large the hardened part of each layer is.",
        Change => "peel.change" = "Area change",
        ChangeHelp => "peel.change_help" = "How much the area differs from the layer below.",
        Shift => "peel.shift" = "Centre shift",
        ShiftHelp => "peel.shift_help" = "How far the middle of the layer moves.",
        Risk => "peel.risk" = "Risk",
        RiskHelp => "peel.risk_help"
            = "Layers that suddenly grow or move, compared with the rest of this print.",
        /// Placeholder: `layer`.
        Layer => "peel.layer" = "Layer {layer}",
        /// Placeholders: `layer`, `value`.
        Here => "peel.here" = "Layer {layer}: {value}",
        /// Placeholders: `value`, `layer`.
        Peak => "peel.peak" = "Peak: {value}, layer {layer}",
        /// Placeholders: `name`, `value`.
        Named => "peel.named" = "{name}: {value}",
        GoTo => "peel.go_to" = "Go to",
        GoToHelp => "peel.go_to_help" = "Shows the layer of the peak.",
        Graph => "peel.graph" = "Peel graph",
        Axis => "peel.axis" = "Layer",
        /// Placeholder: `value`.
        Limit => "peel.limit" = "limit {value}",
        FastLift => "peel.fast_lift" = "Fast lift on a large layer.",
        ShortLift => "peel.short_lift" = "Short lift on a large layer.",
        CupColour => "peel.cup_colour" = "Suction cup",
        Unsliced => "peel.unsliced" = "Slice to see the peel.",
        Slice => "peel.slice" = "Slice",
        SliceHelp => "peel.slice_help" = "Cuts the models into the layers the printer needs.",
    }
}

/// A lift faster than this, millimetres per second, is fast for a large layer.
const FAST_LIFT_MM_S: f64 = 1.5;
/// The share of the largest area over which a fast lift is marked.
const FAST_LIFT_SHARE: f64 = 0.40;
/// A lift, both stages together, under this many millimetres is short for a large layer.
const SHORT_LIFT_MM: f64 = 2.5;
/// The share of the largest area over which a short lift is marked.
const SHORT_LIFT_SHARE: f64 = 0.45;
/// The shares of the whole from which a value is [`Level::Middle`], [`Level::High`] and
/// [`Level::Top`].
pub(crate) const SHARES: [f64; 3] = [0.25, 0.55, 0.80];

/// The room beside and below the plot for the marks of the axes, in logical pixels.
const LEFT: f32 = 76.0;
const BELOW: f32 = 20.0;
/// The least height of the graph, in logical pixels.
const LEAST_HEIGHT: f32 = 80.0;
/// The height of the bar of a cup, in logical pixels.
const CUP_BAR: f32 = 6.0;
/// The side of the square of a colour in the legend, in logical pixels.
const SQUARE: f32 = 10.0;
/// How much of its height a tinted level or band covers what is under it.
const TINT: f32 = 0.35;

/// How high a value stands: a pull against the limit of the printer, any other value against the
/// peak of its print.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    /// Under 0.25 of the whole.
    Low,
    /// From 0.25 of the whole.
    Middle,
    /// From 0.55 of the whole.
    High,
    /// From 0.80 of the whole.
    Top,
    /// A layer that grows suddenly.
    Growth,
}

impl Level {
    /// The role whose colour the level is drawn in.
    pub(crate) fn role(self) -> Role {
        match self {
            Level::Low => Role::PeelLow,
            Level::Middle => Role::PeelMiddle,
            Level::High => Role::PeelHigh,
            Level::Top => Role::PeelTop,
            Level::Growth => Role::PeelGrowth,
        }
    }
}

/// The force that the levels of `value` are shares of, newtons: for the pull the peel limit of the
/// printer of `plate`, when it states one.
pub(crate) fn peel_limit(document: &Document, plate: ObjectId, value: PeelValue) -> Option<f64> {
    machine(document, plate)
        .filter(|_| value == PeelValue::Pull)
        .and_then(|machine| match machine.values.get(&name("peel_limit")) {
            Some(&Value::Number { value, .. }) => Some(value),
            _ => None,
        })
}

/// What the shares of the levels are shares of: `limit`, without one the peak of `values`.
fn whole(values: &[f64], limit: Option<f64>) -> f64 {
    limit.unwrap_or_else(|| values.get(peak(values)).map_or(0.0, |value| value.abs()))
}

/// The values from which a layer is [`Level::Middle`], [`Level::High`] and [`Level::Top`] in
/// [`levels`].
pub(crate) fn level_starts(
    value: PeelValue,
    figures: &[LayerFigure],
    changes: &Changes,
    limit: Option<f64>,
) -> [f64; 3] {
    if value == PeelValue::Risk {
        // The bounds of `risk_level`.
        return [1.0, 2.0, 3.0];
    }
    let whole = whole(&values(value, figures, changes), limit);
    SHARES.map(|share| share * whole)
}

/// The number of each layer that `value` names.
pub(crate) fn values(value: PeelValue, figures: &[LayerFigure], changes: &Changes) -> Vec<f64> {
    match value {
        PeelValue::Pull => figures.iter().map(|figure| figure.pull_n).collect(),
        PeelValue::Area => figures.iter().map(|figure| figure.area_mm2).collect(),
        PeelValue::Growth => changes.area_percent.clone(),
        PeelValue::Shift => changes.shift_mm.clone(),
        PeelValue::Risk => changes.risk.clone(),
    }
}

/// The lowest of the layers whose value is farthest from 0.
fn peak(values: &[f64]) -> usize {
    let mut peak = 0;
    for (at, value) in values.iter().enumerate() {
        if value.abs() > values[peak].abs() {
            peak = at;
        }
    }
    peak
}

/// The level of each layer for `value`: by its share of `limit`, without one of the peak, and for
/// a risk by [`risk_level`]. A layer that grows suddenly is [`Level::Growth`].
///
/// A share of the peak alone would paint a harmless pull red in every small print.
pub(crate) fn levels(
    value: PeelValue,
    figures: &[LayerFigure],
    changes: &Changes,
    limit: Option<f64>,
) -> Vec<Level> {
    let values = values(value, figures, changes);
    let whole = whole(&values, limit);
    let level = |number: f64| {
        if value == PeelValue::Risk {
            return match risk_level(number) {
                RiskLevel::None => Level::Low,
                RiskLevel::Low => Level::Middle,
                RiskLevel::Medium => Level::High,
                RiskLevel::High => Level::Top,
            };
        }
        let share = if whole > 0.0 {
            number.abs() / whole
        } else {
            0.0
        };
        match SHARES.iter().filter(|&&from| share >= from).count() {
            0 => Level::Low,
            1 => Level::Middle,
            2 => Level::High,
            _ => Level::Top,
        }
    };
    let mut levels: Vec<Level> = values.into_iter().map(level).collect();
    for &layer in &changes.growth {
        levels[layer as usize] = Level::Growth;
    }
    levels
}

/// What one point across the graph stands for.
#[derive(Debug, Clone, PartialEq)]
struct Point {
    layers: Range<usize>,
    low: f64,
    high: f64,
}

/// `values` as at most `most` points, each with the lowest and the highest of its layers.
fn points(values: &[f64], most: usize) -> Vec<Point> {
    let count = values.len().min(most);
    (0..count)
        .map(|at| {
            let layers = at * values.len() / count..(at + 1) * values.len() / count;
            let part = &values[layers.clone()];
            Point {
                low: part.iter().copied().fold(f64::INFINITY, f64::min),
                high: part.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                layers,
            }
        })
        .collect()
}

/// How the plate lifts after a layer.
#[derive(Debug, Clone, Copy)]
struct Lift {
    /// The speed of the first stage, which parts the layer from the film.
    speed_mm_s: f64,
    /// Both stages together.
    height_mm: f64,
}

/// The runs of large layers that lift fast, and those that lift short. `bottom` moves the first
/// `bottom_layers` layers, `normal` the others.
fn bands(
    figures: &[LayerFigure],
    bottom_layers: u32,
    bottom: Lift,
    normal: Lift,
) -> [Vec<Range<usize>>; 2] {
    let most = figures.iter().map(|f| f.area_mm2).fold(0.0, f64::max);
    let lift = |layer: usize| {
        if layer < bottom_layers as usize {
            bottom
        } else {
            normal
        }
    };
    let runs = |marked: &dyn Fn(usize) -> bool| {
        let mut runs: Vec<Range<usize>> = Vec::new();
        for layer in (0..figures.len()).filter(|&layer| marked(layer)) {
            match runs.last_mut() {
                Some(run) if run.end == layer => run.end += 1,
                _ => runs.push(layer..layer + 1),
            }
        }
        runs
    };
    [
        runs(&|layer| {
            lift(layer).speed_mm_s > FAST_LIFT_MM_S
                && figures[layer].area_mm2 > FAST_LIFT_SHARE * most
        }),
        runs(&|layer| {
            lift(layer).height_mm < SHORT_LIFT_MM
                && figures[layer].area_mm2 > SHORT_LIFT_SHARE * most
        }),
    ]
}

/// The name of `value`.
pub(crate) fn value_name(value: PeelValue) -> PeelText {
    match value {
        PeelValue::Pull => PeelText::Pull,
        PeelValue::Area => PeelText::Area,
        PeelValue::Growth => PeelText::Change,
        PeelValue::Shift => PeelText::Shift,
        PeelValue::Risk => PeelText::Risk,
    }
}

/// What `value` is, in a sentence.
pub(crate) fn value_help(strings: &Strings, value: PeelValue) -> &str {
    match value {
        PeelValue::Pull => strings.text(SummaryText::StrongestPullHelp),
        PeelValue::Area => strings.text(PeelText::AreaHelp),
        PeelValue::Growth => strings.text(PeelText::ChangeHelp),
        PeelValue::Shift => strings.text(PeelText::ShiftHelp),
        PeelValue::Risk => strings.text(PeelText::RiskHelp),
    }
}

/// `number` of `value` with its unit.
pub(crate) fn told(value: PeelValue, number: f64) -> String {
    match value {
        PeelValue::Pull => size_text(&IssueSize::ForceN(number)),
        PeelValue::Area => size_text(&IssueSize::AreaMm2(number)),
        PeelValue::Growth => format!("{number:.0} %"),
        PeelValue::Shift => size_text(&IssueSize::LengthMm(number)),
        PeelValue::Risk => format!("{number:.1}"),
    }
}

/// A mark of the value axis, with as many decimals as the step between marks needs.
fn mark(value: PeelValue, number: f64, step: f64) -> String {
    let decimals = (-step.log10().floor()).max(0.0) as usize;
    let unit = match value {
        PeelValue::Pull => " N",
        PeelValue::Area => " mm\u{b2}",
        PeelValue::Growth => " %",
        PeelValue::Shift => " mm",
        PeelValue::Risk => "",
    };
    format!("{number:.decimals$}{unit}")
}

fn layer_text(layer: usize) -> String {
    grouped(layer as u64 + 1)
}

/// Shows layer `layer`, counted from 0, through `view.layer`.
pub(super) fn go_to(cx: &mut PanelContext<'_>, layer: usize) {
    let settings = [(name("layer"), Value::Int(layer as i64))];
    cx.run_command(
        command_id("view.layer"),
        settings.into_iter().collect(),
        None,
    );
}

/// What the graph draws.
struct Graph {
    value: PeelValue,
    figures: std::sync::Arc<Vec<LayerFigure>>,
    changes: Changes,
    values: Vec<f64>,
    levels: Vec<Level>,
    /// The machine's peel limit, newtons, while the pull is drawn.
    limit: Option<f64>,
    /// The layers of each cup that is not hidden.
    cups: Vec<Range<u32>>,
    /// The large layers that lift fast, and those that lift short.
    bands: [Vec<Range<usize>>; 2],
    /// The layer on show.
    layer: usize,
}

impl Graph {
    /// The graph of `info`, which has at least one figure.
    fn read(cx: &PanelContext<'_>, info: &SliceInfo) -> Graph {
        let session = cx.session();
        let document = session.editor().document();
        let plate = plate_of(session);
        let value = session.peel_value();
        let figures = std::sync::Arc::clone(&info.figures);
        let changes = changes(&figures);
        let limit = peel_limit(document, plate, value);
        let heights = cx.layer_heights();
        let cups = cx
            .issues()
            .issues
            .iter()
            .filter(|issue| issue.kind == IssueKind::Cup && !issue.hidden)
            .filter_map(|issue| issue.layers.as_ref())
            .map(|layers| heights.shown_range(layers))
            .collect();
        let print = print_settings(document, plate).filter(|print| states_movement(&print.file));
        let bands = print.map_or_else(Default::default, |print| {
            let [bottom, normal] = [print.bottom, print.normal].map(|moves| Lift {
                speed_mm_s: moves.lift[0].speed_mm_s,
                height_mm: moves.lift[0].height_mm + moves.lift[1].height_mm,
            });
            bands(&figures, print.bottom_layers, bottom, normal)
        });
        Graph {
            value,
            values: values(value, &figures, &changes),
            levels: levels(value, &figures, &changes, limit),
            limit,
            cups,
            bands,
            layer: (session.view_state().layer as usize).min(figures.len() - 1),
            figures,
            changes,
        }
    }

    /// The lowest and highest value of the axis.
    fn span(&self) -> [f64; 2] {
        let most = self.values[peak(&self.values)].abs();
        let most = self.limit.map_or(most, |limit| most.max(limit));
        let top = if most > 0.0 { most * 1.08 } else { 1.0 };
        // A change of area goes both ways, so its zero stands in the middle.
        let low = if self.value == PeelValue::Growth {
            -top
        } else {
            0.0
        };
        [low, top]
    }

    fn paint(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        visuals: &egui::Visuals,
        strings: &Strings,
    ) {
        let count = self.values.len();
        let [low, top] = self.span();
        let x = |layers_before: f32| plot.left() + plot.width() * layers_before / count as f32;
        let middle = |layer: usize| x(layer as f32 + 0.5);
        let y = |number: f64| plot.bottom() - plot.height() * ((number - low) / (top - low)) as f32;
        let themed = |role| theme::colour(painter.ctx(), role);
        let font = FontId::proportional(11.0);
        let weak = visuals.weak_text_color();
        let grid = Stroke::new(1.0, weak.gamma_multiply(0.3));

        let step = round_step((top - low) / 4.0);
        let mut number = (low / step).ceil() * step;
        while number <= top {
            painter.hline(plot.x_range(), y(number), grid);
            let at = Pos2::new(plot.left() - 4.0, y(number));
            let text = mark(self.value, number, step);
            painter.text(at, Align2::RIGHT_CENTER, text, font.clone(), weak);
            number += step;
        }
        let step = round_step(count as f64 / 5.0).max(1.0) as usize;
        for layer in (step..=count).step_by(step) {
            let at = Pos2::new(middle(layer - 1), plot.bottom() + 2.0);
            let text = grouped(layer as u64);
            painter.text(at, Align2::CENTER_TOP, text, font.clone(), weak);
        }
        let at = Pos2::new(plot.left() - 4.0, plot.bottom() + 6.0);
        let axis = strings.text(PeelText::Axis);
        painter.text(at, Align2::RIGHT_TOP, axis, font.clone(), weak);

        let bands = [themed(Role::Warning), themed(Role::Paint)];
        for (runs, colour) in self.bands.iter().zip(bands) {
            for run in runs {
                let part =
                    Rect::from_x_y_ranges(x(run.start as f32)..=x(run.end as f32), plot.y_range());
                painter.rect_filled(part, 0.0, colour.gamma_multiply(TINT));
            }
        }

        let mut line = Vec::new();
        for point in points(&self.values, plot.width().max(1.0) as usize) {
            let level = self.levels[point.layers.clone()].iter().max();
            let colour = themed(level.map_or(Level::Low, |&level| level).role());
            let sides = x(point.layers.start as f32)..=x(point.layers.end as f32);
            let ends = y(point.high.max(0.0))..=y(point.low.min(0.0));
            let part = Rect::from_x_y_ranges(sides, ends);
            painter.rect_filled(part, 0.0, colour.gamma_multiply(0.6));
            let at = (x(point.layers.start as f32) + x(point.layers.end as f32)) / 2.0;
            line.push(Pos2::new(at, y(point.low)));
            if point.high > point.low {
                line.push(Pos2::new(at, y(point.high)));
            }
        }
        let stroke = Stroke::new(1.5, visuals.text_color());
        painter.line(line, stroke);
        if low < 0.0 {
            painter.hline(plot.x_range(), y(0.0), Stroke::new(1.0, weak));
        }

        for &layer in &self.changes.growth {
            let layer = layer as usize;
            let top_of = Pos2::new(middle(layer), y(self.values[layer]));
            let colour = themed(Level::Growth.role());
            painter.line_segment(
                [Pos2::new(top_of.x, plot.bottom()), top_of],
                Stroke::new(1.0, colour),
            );
            painter.circle_filled(top_of, 3.0, colour);
        }

        for cup in &self.cups {
            let sides = x(cup.start as f32)..=x((cup.end as usize).min(count) as f32);
            let ends = plot.bottom() - CUP_BAR..=plot.bottom();
            let part = Rect::from_x_y_ranges(sides, ends);
            painter.rect_filled(part, 0.0, themed(Role::Cup));
        }

        if let Some(limit) = self.limit {
            let ends = [
                Pos2::new(plot.left(), y(limit)),
                Pos2::new(plot.right(), y(limit)),
            ];
            let stroke = Stroke::new(1.5, visuals.warn_fg_color);
            painter.extend(Shape::dashed_line(&ends, stroke, 6.0, 4.0));
            let text = strings.format(PeelText::Limit, &[("value", &told(self.value, limit))]);
            let at = Pos2::new(plot.right(), y(limit) - 2.0);
            painter.text(at, Align2::RIGHT_BOTTOM, text, font, visuals.warn_fg_color);
        }

        let shown = Pos2::new(middle(self.layer), y(self.values[self.layer]));
        let stroke = Stroke::new(1.0, visuals.strong_text_color());
        painter.vline(shown.x, plot.y_range(), stroke);
        painter.circle_filled(shown, 4.0, visuals.strong_text_color());
    }

    /// The values of layer `layer` and the sentences about what is marked on it.
    fn tooltip(&self, ui: &mut egui::Ui, strings: &Strings, layer: usize) {
        let number = layer_text(layer);
        let args = [("layer", number.as_str())];
        ui.strong(strings.format(PeelText::Layer, &args));
        for value in PeelValue::ALL {
            let number = values(value, &self.figures, &self.changes)[layer];
            let number = told(value, number);
            let args = [
                ("name", strings.text(value_name(value))),
                ("value", number.as_str()),
            ];
            ui.label(strings.format(PeelText::Named, &args));
        }
        ui.weak(value_help(strings, self.value));
        let [fast, short] = &self.bands;
        for (runs, text) in [(fast, PeelText::FastLift), (short, PeelText::ShortLift)] {
            if runs.iter().any(|run| run.contains(&layer)) {
                ui.label(strings.text(text));
            }
        }
        if self.cups.iter().any(|cup| cup.contains(&(layer as u32))) {
            ui.label(strings.text(SummaryText::CupHelp));
        }
    }

    /// The choice of what is drawn, the layer on show and the peak with the button to it.
    fn header(&self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let strings = cx.strings();
        ui.horizontal_wrapped(|ui| {
            ui.label(strings.text(PeelText::Show));
            let mut chosen = self.value;
            egui::ComboBox::from_id_salt("peel.show")
                .selected_text(strings.text(value_name(self.value)))
                .show_ui(ui, |ui| {
                    for value in PeelValue::ALL {
                        let label = strings.text(value_name(value));
                        ui.selectable_value(&mut chosen, value, label)
                            .on_hover_text(value_help(strings, value));
                    }
                })
                .response
                .on_hover_text(strings.text(PeelText::ShowHelp))
                .accessible_name(strings.text(PeelText::Show));
            if chosen != self.value {
                let choice = Value::Choice(chosen.choice_id().to_owned());
                let settings = [(name("value"), choice)].into_iter().collect();
                cx.run_command(command_id("preview.peel_shows"), settings, None);
            }
            let help = value_help(strings, self.value);
            let layer = layer_text(self.layer);
            let number = told(self.value, self.values[self.layer]);
            let args = [("layer", layer.as_str()), ("value", number.as_str())];
            ui.label(strings.format(PeelText::Here, &args))
                .on_hover_text(help);
            let peak = peak(&self.values);
            let layer = layer_text(peak);
            let number = told(self.value, self.values[peak]);
            let args = [("layer", layer.as_str()), ("value", number.as_str())];
            ui.label(strings.format(PeelText::Peak, &args))
                .on_hover_text(help);
            let button = ui.button(strings.text(PeelText::GoTo));
            if button
                .on_hover_text(strings.text(PeelText::GoToHelp))
                .clicked()
            {
                go_to(cx, peak);
            }
        });
    }

    /// What each colour of the graph stands for.
    fn legend(&self, ui: &mut egui::Ui, strings: &Strings) {
        let help = value_help(strings, self.value);
        let [middle, high, top] =
            level_starts(self.value, &self.figures, &self.changes, self.limit)
                .map(|start| told(self.value, start));
        let mut entries = vec![
            (
                Level::Low.role(),
                1.0,
                strings.format(View3dText::Under, &[("value", &middle)]),
                help,
            ),
            (
                Level::Middle.role(),
                1.0,
                strings.format(View3dText::Between, &[("low", &middle), ("high", &high)]),
                help,
            ),
            (
                Level::High.role(),
                1.0,
                strings.format(View3dText::Between, &[("low", &high), ("high", &top)]),
                help,
            ),
            (
                Level::Top.role(),
                1.0,
                strings.format(View3dText::Over, &[("value", &top)]),
                help,
            ),
        ];
        if !self.changes.growth.is_empty() {
            let words = strings.text(View3dText::SuddenGrowth).to_owned();
            let help = strings.text(View3dText::SuddenGrowthHelp);
            entries.push((Level::Growth.role(), 1.0, words, help));
        }
        let [fast, short] = &self.bands;
        for (runs, role, words) in [
            (fast, Role::Warning, PeelText::FastLift),
            (short, Role::Paint, PeelText::ShortLift),
        ] {
            if !runs.is_empty() {
                let words = strings.text(words);
                entries.push((role, TINT, words.to_owned(), words));
            }
        }
        if !self.cups.is_empty() {
            let words = strings.text(PeelText::CupColour).to_owned();
            entries.push((Role::Cup, 1.0, words, strings.text(SummaryText::CupHelp)));
        }
        ui.horizontal_wrapped(|ui| {
            for (role, strength, words, help) in entries {
                let colour = theme::colour(ui.ctx(), role).gamma_multiply(strength);
                let ink = ui.visuals().text_color();
                let galley =
                    ui.painter()
                        .layout_no_wrap(words.clone(), FontId::proportional(11.0), ink);
                let size = galley.size() + egui::vec2(SQUARE + 4.0, 0.0);
                let (area, response) = ui.allocate_exact_size(size, Sense::hover());
                let square = Rect::from_min_size(
                    Pos2::new(area.left(), area.center().y - SQUARE / 2.0),
                    egui::Vec2::splat(SQUARE),
                );
                ui.painter().rect_filled(square, 2.0, colour);
                let at = Pos2::new(square.right() + 4.0, area.top());
                ui.painter().galley(at, galley, ink);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
                response.on_hover_text(help);
            }
        });
    }

    /// Draws the graph in the room that is left, and takes its clicks, drags and keys.
    fn show(&self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let strings = cx.strings();
        let size = egui::vec2(
            ui.available_width(),
            ui.available_height().max(LEAST_HEIGHT),
        );
        let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let response = response.accessible_name(strings.text(PeelText::Graph));
        let plot = Rect::from_min_max(
            Pos2::new(area.left() + LEFT, area.top() + 4.0),
            Pos2::new(area.right() - 4.0, area.bottom() - BELOW),
        );
        let painter = ui.painter_at(area);
        self.paint(&painter, plot, ui.visuals(), strings);

        let count = self.values.len();
        let layer_at = |at: Pos2| {
            let layer = (at.x - plot.left()) / plot.width() * count as f32;
            (layer.floor().max(0.0) as usize).min(count - 1)
        };
        let mut wanted = None;
        if (response.clicked() || response.dragged())
            && let Some(at) = response.interact_pointer_pos()
        {
            wanted = Some(layer_at(at));
        }
        if response.clicked() || response.drag_started() || cx.take_focus_request() {
            response.request_focus();
        }
        follow_focus(&response);
        if response.has_focus() {
            painter.rect_stroke(
                plot,
                0.0,
                ui.visuals().widgets.active.bg_stroke,
                egui::StrokeKind::Inside,
            );
        }
        if response.has_focus() && !cx.keys_blocked() {
            // The arrows step here and do not move the focus to another widget.
            let filter = egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..egui::EventFilter::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            let step = ui.input_mut(|input| {
                let mut pressed = |key| input.consume_key(Modifiers::NONE, key);
                let up = pressed(Key::ArrowRight) | pressed(Key::ArrowUp);
                let down = pressed(Key::ArrowLeft) | pressed(Key::ArrowDown);
                i32::from(up) - i32::from(down)
            });
            if step != 0 {
                wanted = Some(
                    self.layer
                        .saturating_add_signed(step as isize)
                        .min(count - 1),
                );
            }
        }
        if let Some(wanted) = wanted.filter(|&wanted| wanted != self.layer) {
            go_to(cx, wanted);
        }

        if let Some(at) = response.hover_pos().filter(|&at| plot.contains(at)) {
            let layer = layer_at(at);
            let line = Stroke::new(1.0, ui.visuals().weak_text_color());
            painter.vline(at.x, plot.y_range(), line);
            response.on_hover_ui_at_pointer(|ui| self.tooltip(ui, strings, layer));
        }
    }
}

/// The Peel panel.
#[derive(Default)]
pub(super) struct PeelPanel {
    /// What the time left of a run is measured from.
    left: TimeLeft,
}

impl PanelView for PeelPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        vulcan_prof::scope!(crate::prof::UI, "peel");
        theme::panel(ui, |ui| {
            let info = cx.slice();
            state_line(ui, cx, &info, &mut self.left);
            if !info.figures.is_empty() {
                let graph = Graph::read(cx, &info);
                graph.header(ui, cx);
                graph.legend(ui, cx.strings());
                graph.show(ui, cx);
            } else if info.state != SliceState::Running {
                let strings = cx.strings();
                ui.label(strings.text(PeelText::Unsliced));
                // In the other states the line above offers to slice again.
                if info.state == SliceState::Nothing
                    && info.cannot_slice.is_none()
                    && ui
                        .button(strings.text(PeelText::Slice))
                        .on_hover_text(strings.text(PeelText::SliceHelp))
                        .clicked()
                {
                    cx.invoke(command_id("slice.run"));
                }
            }
        });
    }
}
