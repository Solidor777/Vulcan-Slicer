// SPDX-License-Identifier: AGPL-3.0-only
//! The Problems panel.

use vulcan_cmd::{Fix, FixAct};
use vulcan_graph::{Value, built_in_name, scene};

use super::{ListText, glyph, icon_text, model_of, run, select, text_of};
use crate::panel_context::scrolled_rows;
use crate::properties::fill_in;
use crate::shell_mod::CMD_WORKSPACE;
use crate::theme;
use crate::{PanelContext, PanelView};

#[cfg(test)]
mod tests;

/// The command a fix turns the camera with.
const CMD_GO_TO: &str = "camera.go_to";

/// The Problems panel.
pub(super) struct ProblemsPanel;

impl PanelView for ProblemsPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| problems(ui, cx));
    }
}

fn problems(ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
    let problems = cx.problems();
    if problems.is_empty() {
        ui.weak(cx.strings().text(ListText::NoProblems));
        return;
    }
    let count = problems.len().to_string();
    ui.strong(
        cx.strings()
            .format(ListText::ProblemCount, &[("count", &count)]),
    );
    scrolled_rows(ui, |ui| {
        let document = cx.session().editor().document();
        for problem in problems {
            let text = cx.strings().message(&problem.text);
            let model = problem.model.or_else(|| model_of(document, problem.step?));
            let line = model.map_or_else(
                || text.clone(),
                |model| {
                    let name = text_of(document, model, "name");
                    // A sentence that names its model is not given the name a second time.
                    let named = problem.text.args().get(&built_in_name("name"));
                    if matches!(named, Some(Value::Text(named)) if named == name) {
                        return text.clone();
                    }
                    let number = problem.step.and_then(|step| {
                        let chain = scene::steps_of(document, model);
                        let index = chain.iter().position(|&id| id == step)?;
                        Some((index + 1).to_string())
                    });
                    let mut args = vec![("model", name), ("text", text.as_str())];
                    match &number {
                        Some(number) => {
                            args.push(("number", number));
                            cx.strings().format(ListText::AtStep, &args)
                        }
                        None => cx.strings().format(ListText::AtModel, &args),
                    }
                },
            );
            ui.horizontal(|ui| {
                ui.label(icon_text(glyph::FAILED).color(ui.visuals().error_fg_color));
                ui.label(line);
                // A fix that leads to the trouble takes the place of the panel's own button.
                let leads = problem
                    .fixes
                    .iter()
                    .any(|fix| matches!(fix.act, FixAct::Select { .. } | FixAct::ShowLayer(_) | FixAct::Replace { .. }));
                // A fix that turns the camera to the trouble is done by the panel's own button,
                // so one button goes there.
                let turn = problem.fixes.iter().find_map(|fix| match &fix.act {
                    FixAct::Run { command, params } if command.to_string() == CMD_GO_TO => {
                        Some((command, params))
                    }
                    _ => None,
                });
                if let Some(model) = model
                    && !leads
                    && ui.button(cx.strings().text(ListText::GoTo)).clicked()
                {
                    select(cx, vec![model], problem.step);
                    if let Some((command, params)) = turn {
                        cx.run_command(command.clone(), params.clone(), None);
                    }
                }
                let drawn_above = model.is_some() && !leads;
                for fix in &problem.fixes {
                    let turns = matches!(&fix.act, FixAct::Run { command, .. } if command.to_string() == CMD_GO_TO);
                    if !(turns && drawn_above) {
                        fix_button(ui, cx, fix);
                    }
                }
            });
        }
    });
}

/// Draws the button of `fix` and does what it says when it is pressed.
pub(crate) fn fix_button(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, fix: &Fix) {
    if !ui.button(cx.strings().message(&fix.label)).clicked() {
        return;
    }
    match &fix.act {
        FixAct::Run { command, params } => cx.run_command(command.clone(), params.clone(), None),
        FixAct::Select { model, step } => select(cx, vec![*model], *step),
        FixAct::Replace { model, step, tool } => {
            select(cx, vec![*model], *step);
            // The tools that put a place anew belong to the Prepare workspace.
            let prepare = Value::Choice("prepare".to_owned());
            run(cx, CMD_WORKSPACE, &[("workspace", prepare)]);
            run(cx, "view.tool", &[("tool", Value::Choice(tool.clone()))]);
        }
        FixAct::FillIn { setting } => fill_in(ui.ctx(), cx, setting.clone()),
        FixAct::ShowLayer(layer) => {
            // The Preview workspace is where a layer is looked at.
            let preview = Value::Choice("preview".to_owned());
            run(cx, CMD_WORKSPACE, &[("workspace", preview)]);
            run(cx, "view.layer", &[("layer", Value::Int((*layer).into()))]);
        }
    }
}
