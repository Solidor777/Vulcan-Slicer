// SPDX-License-Identifier: AGPL-3.0-only
//! The table of the layers of a slice.

#[cfg(test)]
mod tests;

use std::fmt::Write as _;

use egui::{Align2, Rect, Sense, TextStyle};
use vulcan_cmd::IssueSize;
use vulcan_cmd::slice::SliceInfo;

use super::peel::go_to;
use super::summary::grouped;
use crate::PanelContext;
use crate::lists::issues::size_text;
use crate::strings::{Strings, define_texts};

define_texts! {
    enum TableText {
        Layer => "preview.table_layer" = "Layer",
        LayerHelp => "preview.table_layer_help" = "Counted from 1 at the plate.",
        Height => "preview.table_height" = "Height",
        HeightHelp => "preview.table_height_help" = "The top of the layer above the plate.",
        Area => "preview.table_area" = "Area",
        AreaHelp => "preview.table_area_help" = "How much of the layer hardens.",
        Pull => "preview.table_pull" = "Pull",
        PullHelp => "preview.table_pull_help"
            = "How hard the layer pulls on the film as it comes off. A guess, not tested on your printer.",
        Time => "preview.table_time" = "Time",
        TimeHelp => "preview.table_time_help"
            = "How long the layer takes: lighting, waiting and moving the plate.",
        Exposure => "preview.table_exposure" = "Exposure",
        ExposureHelp => "preview.table_exposure_help" = "How long the layer is lit.",
        RowHelp => "preview.table_row_help" = "Goes to this layer.",
        Copy => "preview.table_copy" = "Copy",
        CopyHelp => "preview.table_copy_help" = "Copies the table as text with tabs.",
        /// The columns of the copied text, parted by tabs.
        CopyHead => "preview.table_copy_head"
            = "Layer\tHeight mm\tArea mm\u{b2}\tPull N\tTime s\tExposure s",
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

/// The height of the top of layer `layer`, counted from 0, millimetres.
fn height_mm(info: &SliceInfo, layer: usize) -> f64 {
    (layer + 1) as f64 * info.figures_layer_mm
}

/// The time and the exposure of layer `layer`, seconds; none for a layer that is left out of the
/// print file, and while a needed value is missing.
fn times(info: &SliceInfo, layer: usize) -> Option<[f64; 2]> {
    let time = info.times.get(layer).copied().flatten()?;
    Some([time.time_s, time.exposure_s])
}

/// The cells of the row of layer `layer`, counted from 0, as a person reads them.
fn cells(info: &SliceInfo, layer: usize) -> [String; 6] {
    let figure = &info.figures[layer];
    let [time, exposure] = times(info, layer).map_or_else(
        || ["-".to_owned(), "-".to_owned()],
        |times| times.map(|seconds| format!("{seconds:.1} s")),
    );
    [
        grouped(layer as u64 + 1),
        format!("{:.2} mm", height_mm(info, layer)),
        size_text(&IssueSize::AreaMm2(figure.area_mm2)),
        size_text(&IssueSize::ForceN(figure.pull_n)),
        time,
        exposure,
    ]
}

/// The whole table as text, a line for each layer and its cells parted by tabs.
fn text(strings: &Strings, info: &SliceInfo) -> String {
    let mut text = strings.text(TableText::CopyHead).to_owned();
    text.push('\n');
    for (layer, figure) in info.figures.iter().enumerate() {
        let [time, exposure] = times(info, layer).map_or_else(
            || [String::new(), String::new()],
            |times| times.map(|seconds| format!("{seconds:.2}")),
        );
        // Writing to a string does not fail.
        let _ = writeln!(
            text,
            "{}\t{:.3}\t{:.3}\t{:.2}\t{time}\t{exposure}",
            layer + 1,
            height_mm(info, layer),
            figure.area_mm2,
            figure.pull_n,
        );
    }
    text
}

/// The place of each column in the row `row`.
fn columns(row: Rect) -> [Rect; 6] {
    let width = row.width() / COLUMNS.len() as f32;
    std::array::from_fn(|column| {
        let left = row.left() + width * column as f32;
        Rect::from_x_y_ranges(left..=left + width, row.y_range())
    })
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
    let shown = cx.session().view_state().layer as usize;
    let width = ui
        .available_width()
        .max(LEAST_COLUMN * COLUMNS.len() as f32);
    let height = ui.spacing().interact_size.y;
    egui::ScrollArea::horizontal().show(ui, |ui| {
        ui.set_width(width);
        let (head, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
        for (place, (label, help)) in columns(head).into_iter().zip(COLUMNS) {
            let label = egui::Label::new(egui::RichText::new(strings.text(label)).strong());
            ui.put(place, label).on_hover_text(strings.text(help));
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, height, info.figures.len(), |ui, rows| {
                for layer in rows {
                    let cells = cells(info, layer);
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
                    let font = TextStyle::Body.resolve(ui.style());
                    for (place, cell) in columns(row).into_iter().zip(cells) {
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
