// SPDX-License-Identifier: AGPL-3.0-only
//! The table of the layers of a slice.

#[cfg(test)]
mod tests;

use std::fmt::Write as _;

use egui::{Align2, Rect, Sense, TextStyle};
use vulcan_cmd::IssueSize;
use vulcan_cmd::slice::{Moves, SliceInfo, TimesWay};
use vulcan_graph::{Unit, built_in_name as name};
use vulcan_profile::{Field, Kind, fields};

use super::lit_seconds;
use super::peel::go_to;
use super::summary::grouped;
use crate::PanelContext;
use crate::lists::issues::size_text;
use crate::strings::{Strings, define_texts};
use crate::units;

define_texts! {
    enum TableText {
        Layer => "preview.table_layer" = "Layer",
        LayerHelp => "preview.table_layer_help" = "Counted from 1 at the plate.",
        Height => "preview.table_height" = "Height",
        HeightHelp => "preview.table_height_help" = "The top of the layer above the plate.",
        Area => "preview.table_area" = "Area",
        AreaHelp => "preview.table_area_help" = "How much of the layer hardens.",
        Pull => "preview.table_pull" = "Peel",
        PullHelp => "preview.table_pull_help"
            = "How hard the layer pulls on the film as it comes off. A guess, not tested on your printer.",
        Time => "preview.table_time" = "Time",
        TimeHelp => "preview.table_time_help"
            = "How long the layer takes: lighting, waiting and moving the plate.",
        Exposure => "preview.table_exposure" = "Exposure",
        ExposureHelp => "preview.table_exposure_help"
            = "How long the layer is lit. After a slash: parts drawn darker, for less time.",
        RowHelp => "preview.table_row_help" = "Goes to this layer.",
        Copy => "preview.table_copy" = "Copy",
        CopyHelp => "preview.table_copy_help" = "Copies the table, ready to paste into a spreadsheet.",
        /// The columns of the copied text, parted by tabs.
        CopyHead => "preview.table_copy_head"
            = "Layer\tHeight mm\tArea mm\u{b2}\tPeel N\tTime s\tExposure s",
        Same => "preview.table_same" = "Same on every layer:",
    }
}

/// The name of each column and what is told of it.
const COLUMNS: [(TableText, TableText); 6] = [
    (TableText::Layer, TableText::LayerHelp),
    (TableText::Height, TableText::HeightHelp),
    (TableText::Area, TableText::AreaHelp),
    (TableText::Pull, TableText::PullHelp),
    (TableText::Time, TableText::TimeHelp),
    (TableText::Exposure, TableText::ExposureHelp),
];
/// The least width of a column, points.
const LEAST_COLUMN: f32 = 80.0;
/// The room the name of a column has beside it, points.
const HEAD_ROOM: f32 = 16.0;

/// A movement setting: the resin setting that names it, its unit and its value on a layer.
type Movement = (&'static str, Unit, fn(&Moves) -> f64);

/// The movement of a layer, in the order of the resin profile.
const MOVEMENTS: [Movement; 9] = [
    ("normal_lift_1", Unit::Millimetre, |of| of.lift[0].height_mm),
    ("normal_lift_1_speed", Unit::MillimetrePerSecond, |of| {
        of.lift[0].speed_mm_s
    }),
    ("normal_lift_2", Unit::Millimetre, |of| of.lift[1].height_mm),
    ("normal_lift_2_speed", Unit::MillimetrePerSecond, |of| {
        of.lift[1].speed_mm_s
    }),
    ("normal_return_1_speed", Unit::MillimetrePerSecond, |of| {
        of.down_speed_mm_s[0]
    }),
    ("normal_return_2_speed", Unit::MillimetrePerSecond, |of| {
        of.down_speed_mm_s[1]
    }),
    ("normal_rest_before_exposure", Unit::Second, |of| {
        of.rest_before_exposure_s
    }),
    ("normal_rest_before_lift", Unit::Second, |of| {
        of.rest_before_lift_s
    }),
    ("normal_rest_after_lift", Unit::Second, |of| {
        of.rest_after_lift_s
    }),
];

/// The movement settings of a print: those that differ between layers, which are columns, and
/// those with one value on all layers.
#[derive(Default)]
struct Movements {
    columns: Vec<(&'static Field, Movement)>,
    same: Vec<(&'static Field, Unit, f64)>,
}

impl Movements {
    /// The movement settings of `info`; none for a print file that states no movement.
    fn of(info: &SliceInfo) -> Movements {
        let mut all = Movements::default();
        let mut moves = info.times.iter().flatten().filter_map(|of| of.moves);
        let Some(first) = moves.next() else {
            return all;
        };
        let moves: Vec<Moves> = moves.collect();
        for movement in MOVEMENTS {
            let (setting, unit, value) = movement;
            let field = fields(Kind::Resin)
                .iter()
                .find(|field| field.def.name == name(setting))
                .expect("a resin profile holds the setting");
            if moves.iter().all(|of| value(of) == value(&first)) {
                all.same.push((field, unit, value(&first)));
            } else {
                all.columns.push((field, movement));
            }
        }
        all
    }
}

/// The height of the top of layer `layer`, counted from 0, millimetres.
fn height_mm(info: &SliceInfo, layer: usize) -> f64 {
    (layer + 1) as f64 * info.figures_layer_mm
}

/// The time of layer `layer`, seconds; none for a layer that is left out of the print file, and
/// while a needed value is missing.
fn time_s(info: &SliceInfo, layer: usize) -> Option<f64> {
    Some(info.times.get(layer)?.as_ref()?.time_s)
}

/// How long each exposure of layer `layer` adds, in seconds, such as "2.0 + 0.25", or, where less
/// time is drawn darker, the layer's time and then each shorter one, such as "3.0 / 1.96"; none
/// where the layer has no time.
fn exposures(info: &SliceInfo, layer: usize) -> Option<String> {
    let of = info.times.get(layer)?.as_ref()?;
    let each: Vec<String> = std::iter::once(&of.exposure_s)
        .chain(&of.added_s)
        .map(|&seconds| lit_seconds(seconds))
        .collect();
    let darker = of.darker_s.iter().map(|&seconds| lit_seconds(seconds));
    let lit = std::iter::once(each.join(" + ")).chain(darker);
    Some(lit.collect::<Vec<_>>().join(" / "))
}

/// The movement of layer `layer`; none where the layer has no time.
fn moves(info: &SliceInfo, layer: usize) -> Option<Moves> {
    info.times.get(layer)?.as_ref()?.moves
}

/// The cells of the row of layer `layer`, counted from 0, as a person reads them.
fn cells(info: &SliceInfo, movements: &Movements, layer: usize) -> Vec<String> {
    let figure = &info.figures[layer];
    let time = time_s(info, layer).map_or_else(|| "-".to_owned(), |time| format!("{time:.1} s"));
    let exposure =
        exposures(info, layer).map_or_else(|| "-".to_owned(), |each| format!("{each} s"));
    let mut cells = vec![
        grouped(layer as u64 + 1),
        format!("{} mm", units::number(height_mm(info, layer))),
        size_text(&IssueSize::AreaMm2(figure.area_mm2)),
        size_text(&IssueSize::ForceN(figure.pull_n)),
        time,
        exposure,
    ];
    let moves = moves(info, layer);
    cells.extend(movements.columns.iter().map(|&(_, (_, unit, value))| {
        moves.map_or_else(
            || "-".to_owned(),
            |of| units::display_number(unit, value(&of)),
        )
    }));
    cells
}

/// The whole table as text, a line for each layer and its cells parted by tabs.
fn text(strings: &Strings, info: &SliceInfo) -> String {
    let mut text = strings.text(TableText::CopyHead).to_owned();
    // The copied table holds every movement setting, also one with a single value.
    let stated = info.times.iter().flatten().any(|of| of.moves.is_some());
    let movements = if stated { &MOVEMENTS[..] } else { &[] };
    for &(setting, unit, _) in movements {
        let field = fields(Kind::Resin)
            .iter()
            .find(|field| field.def.name == name(setting))
            .expect("a resin profile holds the setting");
        let _ = write!(text, "\t{} {}", field.def.label, units::suffix(unit));
    }
    text.push('\n');
    for (layer, figure) in info.figures.iter().enumerate() {
        let time = time_s(info, layer).map_or_else(String::new, |time| format!("{time:.2}"));
        let exposure = exposures(info, layer).unwrap_or_default();
        // Writing to a string does not fail.
        let _ = write!(
            text,
            "{}\t{:.3}\t{:.3}\t{:.2}\t{time}\t{exposure}",
            layer + 1,
            height_mm(info, layer),
            figure.area_mm2,
            figure.pull_n,
        );
        let moves = moves(info, layer);
        for &(_, unit, value) in movements {
            let value = moves.map_or_else(String::new, |of| {
                units::number(units::to_display(unit, value(&of)))
            });
            let _ = write!(text, "\t{value}");
        }
        text.push('\n');
    }
    text
}

/// The place of each column in the row `row`: each has its least width of `least` and an equal
/// share of what is left.
fn columns(row: Rect, least: &[f32]) -> impl Iterator<Item = Rect> {
    let spare = (row.width() - least.iter().sum::<f32>()) / least.len() as f32;
    least.iter().scan(row.left(), move |left, width| {
        let right = *left + width + spare;
        let place = Rect::from_x_y_ranges(*left..=right, row.y_range());
        *left = right;
        Some(place)
    })
}

/// Writes the movement settings that have one value on all layers.
fn same_line(ui: &mut egui::Ui, strings: &Strings, movements: &Movements) {
    if movements.same.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(strings.text(TableText::Same));
        for &(field, unit, value) in &movements.same {
            let value = units::display_number(unit, value);
            ui.label(format!("{} {value}", field.def.label))
                .on_hover_text(&field.def.help);
        }
    });
}

/// Draws the button that copies the table, the names of the columns and the rows in view. A click
/// on a row goes to its layer. `info` has at least one figure.
pub(super) fn show(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, info: &SliceInfo) {
    let strings = cx.strings();
    let copy = ui.button(strings.text(TableText::Copy));
    if copy
        .on_hover_text(strings.text(TableText::CopyHelp))
        .clicked()
    {
        ui.ctx().copy_text(text(strings, info));
    }
    let movements = Movements::of(info);
    same_line(ui, strings, &movements);
    let shown = cx.session().view_state().layer as usize;
    let heads: Vec<(&str, &str)> = COLUMNS
        .iter()
        .map(|&(label, help)| (strings.text(label), strings.text(help)))
        .chain(
            movements
                .columns
                .iter()
                .map(|(field, _)| (field.def.label.as_str(), field.def.help.as_str())),
        )
        .collect();
    let font = TextStyle::Body.resolve(ui.style());
    let wide = |text: String| {
        let colour = ui.visuals().text_color();
        let galley = ui.painter().layout_no_wrap(text, font.clone(), colour);
        (galley.size().x + HEAD_ROOM).max(LEAST_COLUMN)
    };
    let mut least: Vec<f32> = heads
        .iter()
        .map(|&(label, _)| wide(label.to_owned()))
        .collect();
    // A layer with darker parts states every time in one cell.
    if info.slice_way == TimesWay::Grey {
        let times = info.slice_exposures.iter();
        let times: Vec<String> = times.map(|of| lit_seconds(of.seconds)).collect();
        let exposure = &mut least[5];
        *exposure = exposure.max(wide(format!("{} s", times.join(" / "))));
    }
    let width = ui.available_width().max(least.iter().sum());
    let height = ui.spacing().interact_size.y;
    egui::ScrollArea::horizontal().show(ui, |ui| {
        ui.set_width(width);
        let (head, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
        for (place, (label, help)) in columns(head, &least).zip(heads) {
            let label = egui::Label::new(egui::RichText::new(label).strong());
            ui.put(place, label).on_hover_text(help);
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, height, info.figures.len(), |ui, rows| {
                for layer in rows {
                    let cells = cells(info, &movements, layer);
                    let size = egui::vec2(width, height);
                    let (row, response) = ui.allocate_exact_size(size, Sense::click());
                    let called = format!(
                        "{} {}: {}",
                        strings.text(TableText::Layer),
                        cells[0],
                        cells[1..].join(", ")
                    );
                    let response = response.accessible_name(called);
                    let visuals = ui.visuals();
                    if layer == shown {
                        ui.painter()
                            .rect_filled(row, 0.0, visuals.selection.bg_fill);
                    } else if response.hovered() {
                        ui.painter()
                            .rect_filled(row, 0.0, visuals.widgets.hovered.weak_bg_fill);
                    }
                    for (place, cell) in columns(row, &least).zip(cells) {
                        let at = place.center();
                        let colour = visuals.text_color();
                        ui.painter()
                            .text(at, Align2::CENTER_CENTER, cell, font.clone(), colour);
                    }
                    if response
                        .on_hover_text(strings.text(TableText::RowHelp))
                        .clicked()
                    {
                        go_to(cx, layer);
                    }
                }
            });
    });
}
