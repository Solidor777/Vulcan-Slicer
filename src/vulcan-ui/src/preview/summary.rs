// SPDX-License-Identifier: AGPL-3.0-only
//! Where the slice stands, with the button that leads on, and what printing it takes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vulcan_cmd::slice::{
    PreviewPicture, PrintPart, Refusal, RepairSum, SliceInfo, SliceState, hours_and_minutes,
};
use vulcan_cmd::{IssueSize, JobId, JobState, SummaryPage};
pub(crate) use vulcan_graph::eval::grouped;
use vulcan_graph::{Message, Value, built_in_name as name};

use super::all_layers::AllLayersView;
use super::peel::go_to;
use super::table;
use crate::lists::issues::size_text;
use crate::lists::problems::fix_button;
use crate::panel_context::scrolled_rows;
use crate::profiles::ask_resin;
use crate::shell_mod::{CMD_WORKSPACE, command_id};
use crate::strings::define_texts;
use crate::theme::{self, Role};
use crate::{PanelContext, PanelView, Strings};

#[cfg(test)]
mod tests;

define_texts! {
    pub(super) enum SummaryText {
        /// Placeholder: `percent`.
        Slicing => "preview.slicing" = "Slicing {percent}%",
        /// Placeholders: `percent`, `left`.
        SlicingLeft => "preview.slicing_left" = "Slicing {percent}%, {left} left",
        Stop => "preview.stop" = "Stop",
        SliceAgain => "preview.slice_again" = "Slice again",
        Stopped => "preview.stopped" = "Stopped.",
        /// Placeholder: `why`.
        StoppedBy => "preview.stopped_by" = "Stopped: {why}.",
        /// Placeholder: `why`.
        OutOfDate => "preview.out_of_date" = "Out of date: {why}.",
        Prepare => "preview.go_to_prepare" = "Go to Prepare",
        ChooseResin => "preview.choose_resin" = "Choose resin",
        /// Placeholders: `hours`, `minutes`.
        AboutHours => "preview.about_hours" = "about {hours} h {minutes} min",
        /// Placeholder: `minutes`.
        AboutMinutes => "preview.about_minutes" = "about {minutes} min",
        AtLeastHours => "preview.at_least_hours" = "at least {hours} h {minutes} min",
        AtLeastMinutes => "preview.at_least_minutes" = "at least {minutes} min",
        /// Placeholder: `amount`.
        Millilitres => "preview.millilitres" = "{amount} ml",
        /// Placeholder: `amount`.
        Grams => "preview.grams" = "{amount} g",
        OneLayer => "preview.one_layer" = "1 layer",
        /// Placeholder: `count`.
        Layers => "preview.layers" = "{count} layers",
        NoNumbers => "preview.no_numbers" = "The numbers appear when the plate is sliced.",
        OneBeside => "preview.one_beside" = "1 model beside the plate is not in this slice.",
        /// Placeholder: `count`.
        Beside => "preview.beside" = "{count} models beside the plate are not in this slice.",
        /// Placeholders: `layer`, `force`.
        StrongestPull => "preview.strongest_pull"
            = "Peak peel: {force} N, layer {layer}",
        /// Placeholders: `force`, `limit`, `layer`.
        PullOverLimit => "preview.pull_over_limit"
            = "Peak peel: {force} N, limit {limit} N, layer {layer}",
        /// Placeholder: `amount`.
        Price => "preview.price" = "Price: {amount}",
        StrongestPullHelp => "preview.strongest_pull_help"
            = "The hardest any layer pulls on the film as it comes off. A guess, not tested on your printer.",
        /// Placeholders: `name`, `layer`, `force`.
        Cup => "preview.cup"
            = "{name}: cup at layer {layer}, ~{force}",
        CupHelp => "preview.cup_help"
            = "A hollow that sticks to the film (suction cup). The force is a guess, not tested on your printer.",
        Show => "preview.show_layer" = "Show",
        ShowHelp => "preview.show_layer_help" = "Goes to this layer.",
        OneSpeck => "preview.one_speck" = "1 tiny island left out",
        /// Placeholder: `count`.
        Specks => "preview.specks" = "{count} tiny islands left out",
        OneGap => "preview.one_gap" = "1 gap closed",
        /// Placeholder: `count`.
        Gaps => "preview.gaps" = "{count} gaps closed",
        OneSkipped => "preview.one_skipped" = "1 layer skipped",
        /// Placeholder: `count`.
        Skipped => "preview.skipped" = "{count} layers skipped",
        ChangedHelp => "preview.changed_help" = "What slicing changed: tiny islands left out, gaps closed, empty layers dropped.",
        FirstHelp => "preview.first_changed_help" = "Goes to the first layer that was changed.",
        Smallest => "preview.smallest" = "Smallest",
        /// Placeholders: `layer`, `area`.
        SmallestHelp => "preview.smallest_help"
            = "Goes to the layer that hardens least, layer {layer}: {area}.",
        Largest => "preview.largest" = "Largest",
        /// Placeholders: `layer`, `area`.
        LargestHelp => "preview.largest_help"
            = "Goes to the layer that hardens most, layer {layer}: {area}.",
        /// Placeholder: `part`.
        ToThisLayer => "preview.to_this_layer" = "To this layer: {part}",
        ToThisLayerHelp => "preview.to_this_layer_help"
            = "Time and resin up to and with the layer on show.",
        /// Placeholder: `part`.
        Left => "preview.left" = "Left: {part}",
        LeftHelp => "preview.left_help" = "Time and resin above the layer on show.",
        /// Placeholders: `width`, `height`.
        PictureHelp => "preview.picture_help"
            = "A picture saved in the print file, which the printer shows for it. {width} \u{d7} {height}.",
        Table => "preview.table" = "Table",
        TableHelp => "preview.table_help" = "Height, area, peel force and time of every layer.",
        AllLayers => "preview.all_layers" = "All layers",
        AllLayersHelp => "preview.all_layers_help"
            = "One picture of the print: brighter is hardened in more layers.",
        Back => "preview.back" = "Back",
        BackHelp => "preview.back_help" = "Back to the summary.",
    }
}

/// The most height a picture of the print file is shown with, points.
const PICTURE_HEIGHT: f32 = 100.0;

/// How long until the share shown is read again while the plate is sliced.
const PROGRESS_PERIOD: Duration = Duration::from_millis(100);

/// What the time left of a run is measured from: the job, when it was first seen and the share it
/// had done then.
#[derive(Default)]
pub(super) struct TimeLeft(Option<(JobId, Instant, f32)>);

impl TimeLeft {
    /// The seconds `job` still takes with the share `done`, at the pace since it was first seen;
    /// none until it has moved on from there.
    fn of(&mut self, job: JobId, done: f32) -> Option<u64> {
        let first = self.0.filter(|(seen, ..)| *seen == job);
        let (_, since, from) = *self.0.insert(first.unwrap_or((job, Instant::now(), done)));
        let pace = f64::from(done - from) / since.elapsed().as_secs_f64();
        (pace > 0.0).then(|| (f64::from(1.0 - done) / pace).ceil() as u64)
    }
}

/// A span of seconds as minutes and seconds, with hours from one hour up.
fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// An amount of resin: whole from ten up, else with one decimal.
fn amount(value: f64) -> String {
    if value >= 10.0 {
        grouped(value.round() as u64)
    } else {
        format!("{value:.1}")
    }
}

/// A sentence with the button that helps, when there is one.
fn refusal(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, refusal: &Refusal) {
    ui.horizontal_wrapped(|ui| {
        ui.label(cx.strings().message(&refusal.why));
        if let Some(fix) = &refusal.fix {
            fix_button(ui, cx, fix);
        }
        let no_resin = Message::parse("slice.no_resin").expect("a built-in message key is valid");
        if refusal.why == no_resin
            && ui
                .button(cx.strings().text(SummaryText::ChooseResin))
                .clicked()
        {
            ask_resin(ui.ctx());
        }
    });
}

/// Draws where the slice stands: the share done while it is made, and what keeps the plate from
/// being sliced or the slice from fitting it, each with its button.
pub(super) fn state_line(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    info: &SliceInfo,
    left: &mut TimeLeft,
) {
    let strings = cx.strings();
    let text = match &info.state {
        SliceState::Running => return running(ui, cx, info, left),
        SliceState::Nothing | SliceState::Ready => None,
        SliceState::Stopped { why: None } => Some(strings.text(SummaryText::Stopped).to_owned()),
        SliceState::Stopped { why: Some(why) } => {
            // A failed job tells a whole sentence, a change to the plate only what changed.
            let failed = cx
                .jobs()
                .iter()
                .any(|job| matches!(&job.state, JobState::Failed(told) if told == why));
            let why = strings.message(why);
            Some(if failed {
                why
            } else {
                strings.format(SummaryText::StoppedBy, &[("why", &why)])
            })
        }
        SliceState::OutOfDate { why } => {
            let why = strings.message(why);
            Some(strings.format(SummaryText::OutOfDate, &[("why", &why)]))
        }
    };
    if let Some(text) = text {
        ui.horizontal_wrapped(|ui| {
            ui.label(text);
            // Slicing again is offered only while the plate can be sliced.
            if info.cannot_slice.is_none()
                && ui.button(strings.text(SummaryText::SliceAgain)).clicked()
            {
                cx.invoke(command_id("slice.run"));
            }
        });
    }
    if let Some(why) = &info.cannot_slice {
        refusal(ui, cx, why);
        let empty = Message::parse("slice.nothing").expect("a built-in message key is valid");
        if why.fix.is_none()
            && why.why == empty
            && ui.button(strings.text(SummaryText::Prepare)).clicked()
        {
            let prepare = Value::Choice("prepare".to_owned());
            let settings = [(name("workspace"), prepare)].into_iter().collect();
            cx.run_command(command_id(CMD_WORKSPACE), settings, None);
        }
    } else if info.state == SliceState::Nothing
        && let Some(why) = &info.cannot_save
    {
        refusal(ui, cx, why);
    }
}

/// The share done, the time left and the button that stops the run.
fn running(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, info: &SliceInfo, left: &mut TimeLeft) {
    let Some(job) = info.job else {
        return;
    };
    let done = cx.jobs().iter().find(|known| known.id == job);
    let done = done.map_or(0.0, |job| job.progress);
    let percent = format!("{:.0}", (done * 100.0).floor());
    let strings = cx.strings();
    let text = match left.of(job, done) {
        Some(seconds) => {
            let args = [("percent", percent.as_str()), ("left", &clock(seconds))];
            strings.format(SummaryText::SlicingLeft, &args)
        }
        None => strings.format(SummaryText::Slicing, &[("percent", &percent)]),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(text);
        if ui.button(strings.text(SummaryText::Stop)).clicked() {
            cx.cancel_job(job);
        }
    });
    ui.ctx().request_repaint_after(PROGRESS_PERIOD);
}

/// A line about the layer `layer`, counted from 0, with the button that shows it.
fn shown_layer(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    text: impl Into<egui::WidgetText>,
    help: SummaryText,
    layer: u32,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(text).on_hover_text(cx.strings().text(help));
        let button = ui.button(cx.strings().text(SummaryText::Show));
        if button
            .on_hover_text(cx.strings().text(SummaryText::ShowHelp))
            .clicked()
        {
            go_to(cx, layer as usize);
        }
    });
}

/// The suction cups of the models that are shown.
fn cups(ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
    let strings = cx.strings();
    let document = cx.session().editor().document();
    let list = cx.issues();
    let heights = cx.layer_heights();
    for cup in &list.issues {
        let (Some(model), Some(counted), IssueSize::ForceN(_)) = (cup.model, cup.layer, &cup.size)
        else {
            continue;
        };
        let at_layer = heights.shown(counted);
        if cup.hidden {
            continue;
        }
        let called = document
            .object(model)
            .and_then(|object| object.value(&name("name")));
        let called = match called {
            Some(Value::Text(called)) => called.as_str(),
            _ => "",
        };
        let layer = grouped(u64::from(at_layer) + 1);
        let force = size_text(&cup.size);
        let args = [
            ("name", called),
            ("layer", layer.as_str()),
            ("force", force.as_str()),
        ];
        let text = strings.format(SummaryText::Cup, &args);
        shown_layer(ui, cx, text, SummaryText::CupHelp, at_layer);
    }
}

/// What printing the slice takes, what it leaves out and why it cannot be saved, or in its place
/// the table of the layers or the picture of all of them.
#[derive(Default)]
pub(super) struct SummaryPanel {
    /// The pictures of the print file as they are drawn, with what they were made from.
    pictures: Option<(Arc<Vec<PreviewPicture>>, Vec<egui::TextureHandle>)>,
    all_layers: AllLayersView,
}

impl PanelView for SummaryPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| {
            let page = cx.session().summary_page();
            if page == SummaryPage::Summary {
                scrolled_rows(ui, |ui| self.summary(ui, cx));
                return;
            }
            let strings = cx.strings();
            let back = ui.button(strings.text(SummaryText::Back));
            if back
                .on_hover_text(strings.text(SummaryText::BackHelp))
                .clicked()
            {
                show_page(cx, SummaryPage::Summary);
            }
            let info = cx.slice();
            if info.figures.is_empty() {
                ui.weak(strings.text(SummaryText::NoNumbers));
            } else if page == SummaryPage::Table {
                table::show(ui, cx, &info);
            } else {
                self.all_layers.show(ui, cx);
            }
        });
    }
}

/// Shows `page` in the panel through `preview.summary_shows`.
fn show_page(cx: &mut PanelContext<'_>, page: SummaryPage) {
    let choice = Value::Choice(page.choice_id().to_owned());
    let settings = [(name("page"), choice)].into_iter().collect();
    cx.run_command(command_id("preview.summary_shows"), settings, None);
}

/// About how long `seconds` of printing are; a lower bound where `at_least`.
fn about(strings: &Strings, seconds: f64, at_least: bool) -> String {
    let (hours, minutes) = hours_and_minutes(seconds);
    let minutes = minutes.to_string();
    let (within, beyond) = if at_least {
        (SummaryText::AtLeastMinutes, SummaryText::AtLeastHours)
    } else {
        (SummaryText::AboutMinutes, SummaryText::AboutHours)
    };
    if hours == 0 {
        strings.format(within, &[("minutes", &minutes)])
    } else {
        let hours = grouped(hours);
        let args = [("hours", hours.as_str()), ("minutes", &minutes)];
        strings.format(beyond, &args)
    }
}

/// An amount of resin in millilitres.
fn millilitres(strings: &Strings, ml: f64) -> String {
    strings.format(SummaryText::Millilitres, &[("amount", &amount(ml))])
}

/// The changes of the layer fixes in one line; none when they changed nothing.
fn changed(strings: &Strings, repaired: RepairSum) -> Option<String> {
    let kinds = [
        (repaired.specks, SummaryText::OneSpeck, SummaryText::Specks),
        (repaired.joins, SummaryText::OneGap, SummaryText::Gaps),
        (
            repaired.skipped,
            SummaryText::OneSkipped,
            SummaryText::Skipped,
        ),
    ];
    let told: Vec<String> = kinds
        .into_iter()
        .filter(|&(count, ..)| count > 0)
        .map(|(count, one, many)| {
            if count == 1 {
                strings.text(one).to_owned()
            } else {
                let count = grouped(u64::from(count));
                strings.format(many, &[("count", &count)])
            }
        })
        .collect();
    (!told.is_empty()).then(|| told.join(", "))
}

/// The buttons to the layers that cure least and most.
fn extremes(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, info: &SliceInfo) {
    let strings = cx.strings();
    let cured = || {
        let areas = info.figures.iter().map(|figure| figure.area_mm2);
        areas.enumerate().filter(|&(_, area)| area > 0.0)
    };
    let smallest = cured().min_by(|a, b| a.1.total_cmp(&b.1));
    // Reversed, so that the lowest of several alike is taken.
    let largest = cured().min_by(|a, b| b.1.total_cmp(&a.1));
    ui.horizontal_wrapped(|ui| {
        for (found, label, help) in [
            (smallest, SummaryText::Smallest, SummaryText::SmallestHelp),
            (largest, SummaryText::Largest, SummaryText::LargestHelp),
        ] {
            let Some((layer, area_mm2)) = found else {
                continue;
            };
            let number = grouped(layer as u64 + 1);
            let area = size_text(&IssueSize::AreaMm2(area_mm2));
            let args = [("layer", number.as_str()), ("area", area.as_str())];
            let button = ui.button(strings.text(label));
            if button.on_hover_text(strings.format(help, &args)).clicked() {
                go_to(cx, layer);
            }
        }
    });
}

/// What the print takes up to the layer on show, and what it still takes after it.
fn parts(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, info: &SliceInfo) {
    let strings = cx.strings();
    let last = info.figures.len().saturating_sub(1) as u32;
    let layer = cx.session().view_state().layer.min(last);
    let at_least = info
        .numbers
        .as_ref()
        .is_some_and(|numbers| numbers.at_least);
    let told = |part: PrintPart| {
        let ml = millilitres(strings, part.resin_ml);
        match part.time_s {
            // Nothing is left after the top layer, which is not rounded up to a minute.
            Some(seconds) if seconds > 0.0 => {
                format!("{}, {ml}", about(strings, seconds, at_least))
            }
            _ => ml,
        }
    };
    let [done, left] = info.parts(layer);
    for (part, text, help) in [
        (done, SummaryText::ToThisLayer, SummaryText::ToThisLayerHelp),
        (left, SummaryText::Left, SummaryText::LeftHelp),
    ] {
        ui.label(strings.format(text, &[("part", &told(part))]))
            .on_hover_text(strings.text(help));
    }
}

impl SummaryPanel {
    fn summary(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let info = cx.slice();
        let strings = cx.strings();
        match &info.numbers {
            Some(numbers) => {
                // Where the printer's own moves are left out, the time is a lower bound.
                if let Some(seconds) = numbers.time_s {
                    ui.label(about(strings, seconds, numbers.at_least));
                }
                ui.label(millilitres(strings, numbers.resin_ml));
                if let Some(grams) = numbers.weight_g {
                    let grams = amount(grams);
                    ui.label(strings.format(SummaryText::Grams, &[("amount", &grams)]));
                }
                if let Some(price) = numbers.price {
                    let price = format!("{price:.2}");
                    ui.label(strings.format(SummaryText::Price, &[("amount", &price)]));
                }
                ui.label(if info.layers == 1 {
                    strings.text(SummaryText::OneLayer).to_owned()
                } else {
                    let count = grouped(u64::from(info.layers));
                    strings.format(SummaryText::Layers, &[("count", &count)])
                });
            }
            None => {
                ui.weak(strings.text(SummaryText::NoNumbers));
            }
        }
        match info.beside {
            0 => {}
            1 => {
                ui.label(strings.text(SummaryText::OneBeside));
            }
            count => {
                let count = count.to_string();
                ui.label(strings.format(SummaryText::Beside, &[("count", &count)]));
            }
        }
        if let Some(peel) = info
            .numbers
            .as_ref()
            .and_then(|numbers| numbers.peel.as_ref())
        {
            // Layers are counted from 1 for a person.
            let layer = grouped(u64::from(peel.layer) + 1);
            let force = format!("{:.0}", peel.force_n);
            let text = match peel.limit_n.filter(|_| !peel.over.is_empty()) {
                Some(limit_n) => {
                    let limit = format!("{limit_n:.0}");
                    let args = [
                        ("force", force.as_str()),
                        ("limit", limit.as_str()),
                        ("layer", layer.as_str()),
                    ];
                    let text = strings.format(SummaryText::PullOverLimit, &args);
                    egui::RichText::new(text).color(theme::colour(ui.ctx(), Role::Warning))
                }
                None => {
                    let args = [("layer", layer.as_str()), ("force", force.as_str())];
                    egui::RichText::new(strings.format(SummaryText::StrongestPull, &args))
                }
            };
            shown_layer(ui, cx, text, SummaryText::StrongestPullHelp, peel.layer);
        }
        cups(ui, cx);
        if !info.figures.is_empty() {
            if let Some(text) = changed(strings, info.repaired) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(text)
                        .on_hover_text(strings.text(SummaryText::ChangedHelp));
                    if let Some(first) = info.repaired.first {
                        let button = ui.button(strings.text(SummaryText::Show));
                        if button
                            .on_hover_text(strings.text(SummaryText::FirstHelp))
                            .clicked()
                        {
                            go_to(cx, first as usize);
                        }
                    }
                });
            }
            extremes(ui, cx, &info);
            parts(ui, cx, &info);
            self.pictures(ui, cx, &info.pictures);
            ui.horizontal_wrapped(|ui| {
                for (page, label, help) in [
                    (
                        SummaryPage::Table,
                        SummaryText::Table,
                        SummaryText::TableHelp,
                    ),
                    (
                        SummaryPage::AllLayers,
                        SummaryText::AllLayers,
                        SummaryText::AllLayersHelp,
                    ),
                ] {
                    let button = ui.button(strings.text(label));
                    if button.on_hover_text(strings.text(help)).clicked() {
                        show_page(cx, page);
                    }
                }
            });
        }
        // In every other state the line over the layer says what to do.
        if info.state == SliceState::Ready
            && let Some(why) = &info.cannot_save
        {
            refusal(ui, cx, why);
        }
    }

    /// The pictures of the print file, side by side.
    fn pictures(
        &mut self,
        ui: &mut egui::Ui,
        cx: &PanelContext<'_>,
        pictures: &Arc<Vec<PreviewPicture>>,
    ) {
        let drawn = self
            .pictures
            .take()
            .filter(|(of, _)| Arc::ptr_eq(of, pictures));
        let (_, textures) = self.pictures.insert(drawn.unwrap_or_else(|| {
            let textures = pictures.iter().map(|picture| {
                let size = picture.size.map(|side| side as usize);
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
                ui.ctx()
                    .load_texture("print.picture", image, egui::TextureOptions::LINEAR)
            });
            (Arc::clone(pictures), textures.collect())
        }));
        let strings = cx.strings();
        ui.horizontal_wrapped(|ui| {
            for (texture, picture) in textures.iter().zip(pictures.iter()) {
                let [width, height] = picture.size.map(|side| side.to_string());
                let args = [("width", width.as_str()), ("height", height.as_str())];
                let help = strings.format(SummaryText::PictureHelp, &args);
                let image = egui::Image::new(texture)
                    .max_size(egui::vec2(ui.available_width(), PICTURE_HEIGHT))
                    .alt_text(help.clone());
                ui.add(image).on_hover_text(help);
            }
        });
    }
}
