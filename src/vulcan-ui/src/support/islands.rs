// SPDX-License-Identifier: AGPL-3.0-only
//! The Islands panel: the spots that hold nothing up and those the rules could not reach.

use std::time::Duration;

use vulcan_cmd::checks::CheckState;
use vulcan_cmd::{FixAct, Problem};
use vulcan_graph::eval::StepState;
use vulcan_graph::scene::{self, SUPPORTS};
use vulcan_graph::{ObjectId, Value};

use super::rules::{RulesText, run};
use super::shown_model;
use crate::lists::is_kind;
use crate::lists::problems::fix_button;
use crate::panel_context::{PanelEnv, scrolled_rows};
use crate::strings::define_texts;
use crate::theme;
use crate::{PanelContext, PanelView};

#[cfg(test)]
mod tests;

define_texts! {
    enum IslandsText {
        OneSpot => "support.one_island" = "1 spot has nothing under it.",
        /// Placeholder: `count`.
        Spots => "support.islands_count" = "{count} spots have nothing under them.",
        /// Placeholders: `layer`, `area`.
        Row => "support.island_row" = "Layer {layer}, {area} mm²",
        GoTo => "support.island_go_to" = "Go to",
        Held => "support.every_layer_held" = "Every layer is held.",
        /// Placeholder: `percent`.
        Checking => "support.checking" = "Checking layers, {percent}%",
        Unchecked => "support.unchecked" = "The layers could not be checked.",
        NoPrinter => "support.no_printer" = "Choose a printer first.",
        MakeFirst => "support.make_first" = "The supports have to be made first.",
        /// Placeholders: `name`, `count`.
        Title => "support.islands_title" = "{name} ({count})",
    }
}

/// How often the share of the layers checked is read again.
const REFRESH: Duration = Duration::from_millis(100);

/// How strongly the rows found by an earlier check show while the layers are checked again.
const DIMMED: f32 = 0.5;

/// The title of the panel's tab: `name`, with the number of islands of the shown model when it
/// has any.
pub(crate) fn tab_title(env: PanelEnv<'_>, name: &str) -> String {
    let checks = shown_model(env.session()).and_then(|model| env.engine.checks(model));
    match checks.map_or(0, |checks| checks.islands.len()) {
        0 => name.to_owned(),
        count => {
            let count = count.to_string();
            let args = [("name", name), ("count", count.as_str())];
            env.strings.format(IslandsText::Title, &args)
        }
    }
}

/// The view of the Islands panel.
pub(super) struct IslandsView;

impl PanelView for IslandsView {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let model = shown_model(cx.session());
        theme::panel(ui, |ui| {
            let Some(model) = model else {
                ui.weak(cx.strings().text(RulesText::SelectModel));
                return;
            };
            scrolled_rows(ui, |ui| islands(ui, cx, model));
        });
    }
}

fn islands(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, model: ObjectId) {
    let strings = cx.strings();
    let checks = cx.checks(model);
    let no_printer = checks
        .as_ref()
        .is_some_and(|checks| checks.state == CheckState::NoPrinter);
    let Some(checks) = checks.filter(|checks| checks.supported) else {
        // A hollow model without supports is still looked through for cups and trapped resin.
        if no_printer {
            ui.label(strings.text(IslandsText::NoPrinter));
        } else {
            ui.weak(strings.text(RulesText::NoSupports));
        }
        return;
    };
    let document = cx.session().editor().document();
    let unreached: Vec<Problem> = cx
        .problems()
        .into_iter()
        .filter(|problem| {
            problem.model == Some(model)
                && problem
                    .step
                    .is_some_and(|step| is_kind(document, step, SUPPORTS))
                && problem.fixes.iter().any(|fix| {
                    matches!(&fix.act, FixAct::Run { command, .. }
                        if command.to_string() == "camera.go_to")
                })
        })
        .collect();
    let checking = match checks.state {
        CheckState::Checking { progress } => Some(progress),
        CheckState::Ready | CheckState::Failed | CheckState::NoPrinter => None,
    };
    if let Some(progress) = checking {
        // A step that failed or was stopped gives no layers to check.
        let failed = scene::steps_of(document, model).into_iter().any(|step| {
            matches!(
                cx.evaluator().state(model, step).state,
                StepState::Failed(_)
            )
        });
        if failed {
            ui.label(strings.text(IslandsText::MakeFirst));
        } else {
            let percent = format!("{:.0}", (progress * 100.0).floor());
            ui.label(strings.format(IslandsText::Checking, &[("percent", &percent)]));
            ui.ctx().request_repaint_after(REFRESH);
        }
    } else if checks.state == CheckState::Failed {
        ui.label(strings.text(IslandsText::Unchecked));
    } else if no_printer {
        ui.label(strings.text(IslandsText::NoPrinter));
    } else if checks.islands.is_empty() && unreached.is_empty() {
        ui.label(strings.text(IslandsText::Held));
    }
    ui.scope(|ui| {
        if checking.is_some() {
            ui.multiply_opacity(DIMMED);
        }
        match checks.islands.len() {
            0 => {}
            1 => {
                ui.strong(strings.text(IslandsText::OneSpot));
            }
            count => {
                let count = count.to_string();
                ui.strong(strings.format(IslandsText::Spots, &[("count", &count)]));
            }
        }
        for island in &checks.islands {
            ui.horizontal(|ui| {
                // Layers are counted from 1 for a person.
                let layer = (island.layer + 1).to_string();
                let area = format!("{:.1}", island.area_mm2);
                let args = [("layer", layer.as_str()), ("area", area.as_str())];
                ui.label(strings.format(IslandsText::Row, &args));
                if ui.button(strings.text(IslandsText::GoTo)).clicked() {
                    let at = vec![("at", Value::Point3(island.at))];
                    run(cx, "camera.go_to", at, None);
                }
            });
        }
        for problem in &unreached {
            ui.horizontal_wrapped(|ui| {
                ui.label(strings.message(&problem.text));
                for fix in &problem.fixes {
                    fix_button(ui, cx, fix);
                }
            });
        }
    });
}
