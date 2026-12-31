// SPDX-License-Identifier: AGPL-3.0-only
//! Where the slice stands, with the button that leads on, and what printing it takes.

use std::time::{Duration, Instant};

use vulcan_cmd::slice::{Refusal, SliceInfo, SliceState};
use vulcan_cmd::{IssueSize, JobId, JobState};
use vulcan_graph::{Message, Value, built_in_name as name};

use crate::lists::problems::fix_button;
use crate::panel_context::scrolled_rows;
use crate::shell_mod::{CMD_WORKSPACE, command_id};
use crate::strings::define_texts;
use crate::theme;
use crate::{PanelContext, PanelView};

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
            = "Peak pull: {force} N, layer {layer}",
        StrongestPullHelp => "preview.strongest_pull_help"
            = "An estimate, not calibrated for your printer.",
        /// Placeholders: `name`, `layer`, `force`.
        Cup => "preview.cup"
            = "{name}: cup at layer {layer}, ~{force} N",
        CupHelp => "preview.cup_help"
            = "A suction cup; the force is an estimate, not calibrated for your printer.",
        Show => "preview.show_layer" = "Show",
    }
}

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

/// A whole number with its digits grouped in threes.
pub(super) fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() * 4 / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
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
    text: &str,
    help: SummaryText,
    layer: u32,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(text).on_hover_text(cx.strings().text(help));
        if ui.button(cx.strings().text(SummaryText::Show)).clicked() {
            let settings = [(name("layer"), Value::Int(layer.into()))];
            let settings = settings.into_iter().collect();
            cx.run_command(command_id("view.layer"), settings, None);
        }
    });
}

/// The suction cups of the models that are shown.
fn cups(ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
    let strings = cx.strings();
    let document = cx.session().editor().document();
    let list = cx.issues();
    for cup in &list.issues {
        let (Some(model), Some(at_layer), IssueSize::ForceN(force_n)) =
            (cup.model, cup.layer, cup.size)
        else {
            continue;
        };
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
        let force = format!("{force_n:.0}");
        let args = [
            ("name", called),
            ("layer", layer.as_str()),
            ("force", force.as_str()),
        ];
        let text = strings.format(SummaryText::Cup, &args);
        shown_layer(ui, cx, &text, SummaryText::CupHelp, at_layer);
    }
}

/// What printing the slice takes, what it leaves out and why it cannot be saved.
pub(super) struct SummaryPanel;

impl PanelView for SummaryPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| scrolled_rows(ui, |ui| summary(ui, cx)));
    }
}

fn summary(ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
    let info = cx.slice();
    let strings = cx.strings();
    match &info.numbers {
        Some(numbers) => {
            if let Some(seconds) = numbers.time_s {
                let total = (seconds / 60.0).round().max(1.0) as u64;
                let minutes = (total % 60).to_string();
                // Where the printer's own moves are left out, the time is a lower bound.
                let (within, beyond) = if numbers.at_least {
                    (SummaryText::AtLeastMinutes, SummaryText::AtLeastHours)
                } else {
                    (SummaryText::AboutMinutes, SummaryText::AboutHours)
                };
                ui.label(if total < 60 {
                    strings.format(within, &[("minutes", &minutes)])
                } else {
                    let hours = grouped(total / 60);
                    let args = [("hours", hours.as_str()), ("minutes", &minutes)];
                    strings.format(beyond, &args)
                });
            }
            let ml = amount(numbers.resin_ml);
            ui.label(strings.format(SummaryText::Millilitres, &[("amount", &ml)]));
            if let Some(grams) = numbers.weight_g {
                let grams = amount(grams);
                ui.label(strings.format(SummaryText::Grams, &[("amount", &grams)]));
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
        let args = [("layer", layer.as_str()), ("force", force.as_str())];
        let text = strings.format(SummaryText::StrongestPull, &args);
        shown_layer(ui, cx, &text, SummaryText::StrongestPullHelp, peel.layer);
    }
    cups(ui, cx);
    // In every other state the line over the layer says what to do.
    if info.state == SliceState::Ready
        && let Some(why) = &info.cannot_save
    {
        refusal(ui, cx, why);
    }
}
