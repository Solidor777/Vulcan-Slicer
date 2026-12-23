// SPDX-License-Identifier: AGPL-3.0-only
//! The Problems panel.

use vulcan_graph::scene;

use super::{ListText, glyph, icon_text, model_of, select, text_of};
use crate::panel_context::scrolled_rows;
use crate::{PanelContext, PanelView};

/// The Problems panel.
pub(super) struct ProblemsPanel;

impl PanelView for ProblemsPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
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
                    if let Some(model) = model
                        && ui.button(cx.strings().text(ListText::GoTo)).clicked()
                    {
                        select(cx, vec![model], problem.step);
                    }
                });
            }
        });
    }
}
