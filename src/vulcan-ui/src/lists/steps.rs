// SPDX-License-Identifier: AGPL-3.0-only
//! The Steps panel: the chain of the selected model.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use vulcan_graph::eval::{StepInfo, StepState};
use vulcan_graph::{Document, ObjectId, Value, scene};

use super::{
    ListText, MODEL, glyph, icon_text, is_kind, mark, message, model_of, refusal_at_pointer, run,
    select, switch, text_of, value,
};
use crate::panel_context::{follow_focus, scrolled_rows};
use crate::{Icon, PanelContext, PanelView};

/// How long a step runs before its row shows a spinner, in seconds.
const BUSY_AFTER_S: f64 = 0.3;

/// The dragged step.
struct Dragged(ObjectId);

/// The Steps panel.
#[derive(Default)]
pub(super) struct StepsPanel {
    /// The folds opened or closed here, against what the project says.
    flipped: BTreeSet<ObjectId>,
    /// When each running step was first seen running, in seconds of interface time.
    running_since: BTreeMap<ObjectId, f64>,
}

/// One row to draw.
#[derive(Clone, Copy)]
struct Row<'a> {
    model: ObjectId,
    step: ObjectId,
    /// The place in the chain, from 1.
    number: usize,
    chain: &'a [ObjectId],
}

impl PanelView for StepsPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let session = cx.session();
        let document = session.editor().document();
        let model = session
            .selection()
            .primary()
            .filter(|&id| is_kind(document, id, MODEL))
            .or_else(|| model_of(document, session.selected_step()?));
        let Some(model) = model else {
            ui.weak(cx.strings().text(ListText::NoModel));
            return;
        };
        scrolled_rows(ui, |ui| {
            let name = text_of(document, model, "name");
            ui.strong(cx.strings().format(ListText::StepsOf, &[("name", name)]));
            let chain = scene::steps_of(document, model);
            self.running_since.retain(|step, _| chain.contains(step));
            let mut drawn = Vec::new();
            let mut fold = None;
            let mut open = true;
            for (index, &step) in chain.iter().enumerate() {
                let of = match value(document, step, "fold") {
                    Some(Value::Ref(of)) => *of,
                    _ => None,
                };
                if of != fold {
                    fold = of;
                    open = of.is_none_or(|of| self.fold_heading(ui, cx, of));
                }
                if open {
                    let row = Row {
                        model,
                        step,
                        number: index + 1,
                        chain: &chain,
                    };
                    let rect = ui.push_id(step, |ui| self.row(ui, cx, row)).inner;
                    drawn.push((step, rect));
                }
            }
            add_step(ui, cx, model);
            drop_dragged(ui, cx, &chain, &drawn);
        });
    }
}

impl StepsPanel {
    /// Draws the heading of a folded run of steps and says whether it is open.
    fn fold_heading(&mut self, ui: &mut egui::Ui, cx: &PanelContext<'_>, fold: ObjectId) -> bool {
        let session = cx.session();
        let open = session.open_folds().contains(&fold) != self.flipped.contains(&fold);
        let name = text_of(session.editor().document(), fold, "name");
        let (icon, key) = if open {
            (glyph::CHEVRON_DOWN, ListText::Collapse)
        } else {
            (glyph::CHEVRON_RIGHT, ListText::Expand)
        };
        ui.horizontal(|ui| {
            let label = cx.strings().format(key, &[("name", name)]);
            if switch(ui, icon, &label, None, true).clicked() && !self.flipped.remove(&fold) {
                self.flipped.insert(fold);
            }
            ui.strong(name);
        });
        open
    }

    /// Draws one step and returns where it is.
    fn row(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>, row: Row<'_>) -> egui::Rect {
        let Row {
            model,
            step,
            number,
            chain,
        } = row;
        let session = cx.session();
        let document = session.editor().document();
        let info = cx.evaluator().state(model, step);
        let number_text = number.to_string();
        let args = [("number", number_text.as_str())];
        let head = ui.horizontal(|ui| {
            let grip = ui.add(
                egui::Label::new(icon_text(glyph::GRIP).weak())
                    .selectable(false)
                    .sense(egui::Sense::drag()),
            );
            let grip_name = cx.strings().format(ListText::Drag, &args);
            grip.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &grip_name));
            grip.dnd_set_drag_payload(Dragged(step));
            ui.label(&number_text);
            let import = is_kind(document, step, scene::IMPORT);
            ui.label(icon_text(if import { Icon::OPEN } else { Icon::CUBE }));
            let selected = session.selected_step() == Some(step);
            let response = ui.add(
                egui::Button::selectable(selected, step_name(document, cx, step))
                    .sense(egui::Sense::click_and_drag()),
            );
            follow_focus(&response);
            response.dnd_set_drag_payload(Dragged(step));
            if response.clicked() {
                select(cx, vec![model], Some(step));
            }
            if let Some(time) = info.time {
                let (key, amount) = if time < Duration::from_secs(1) {
                    (ListText::Milliseconds, time.as_millis().to_string())
                } else {
                    (ListText::Seconds, format!("{:.1}", time.as_secs_f64()))
                };
                ui.weak(cx.strings().format(key, &[("time", &amount)]));
            }
            let hovered = ui.rect_contains_pointer(egui::Rect::from_x_y_ranges(
                ui.clip_rect().x_range(),
                ui.min_rect().y_range(),
            )) || response.has_focus();

            let on = value(document, step, "on") != Some(&Value::Bool(false));
            let key = if on {
                ListText::TurnOff
            } else {
                ListText::TurnOn
            };
            let label = if import {
                message(cx, "step.import_on")
            } else {
                cx.strings().format(key, &args)
            };
            ui.add_enabled_ui(!import, |ui| {
                if switch(ui, glyph::POWER, &label, Some(on), !on || hovered).clicked() {
                    let settings = [("step", Value::Ref(Some(step))), ("on", Value::Bool(!on))];
                    run(cx, "step.set_on", &settings);
                }
            });

            let frozen = value(document, step, "frozen") == Some(&Value::Bool(true));
            let (command, key) = if frozen {
                ("step.unfreeze", ListText::Unfreeze)
            } else {
                ("step.freeze", ListText::Freeze)
            };
            let label = cx.strings().format(key, &args);
            let shown = frozen || hovered;
            if switch(ui, glyph::SNOWFLAKE, &label, Some(frozen), shown).clicked() {
                run(cx, command, &[("step", Value::Ref(Some(step)))]);
            }

            let previewed = session.shown().get(&model) == Some(&step);
            let label = if previewed {
                cx.strings().text(ListText::ShowFinal).to_owned()
            } else {
                cx.strings().format(ListText::Preview, &args)
            };
            let shown = previewed || hovered;
            if switch(ui, glyph::EYE, &label, Some(previewed), shown).clicked() {
                let settings = [
                    ("model", Value::Ref(Some(model))),
                    ("step", Value::Ref((!previewed).then_some(step))),
                ];
                run(cx, "step.show", &settings);
            }

            self.state_mark(ui, cx, step, &info);
        });
        let line = ui.horizontal(|ui| {
            ui.add_space(36.0);
            match &info.state {
                StepState::Failed(why) => {
                    let colour = ui.visuals().error_fg_color;
                    ui.colored_label(colour, cx.strings().message(why));
                }
                StepState::WaitingFor(from) => {
                    let at = chain.iter().position(|id| id == from);
                    let at = at.map_or_else(
                        || step_name(document, cx, *from),
                        |index| (index + 1).to_string(),
                    );
                    ui.weak(cx.strings().format(ListText::WaitingFor, &[("step", &at)]));
                }
                StepState::Unknown => {
                    ui.weak(cx.strings().text(ListText::Unknown));
                }
                _ => {
                    ui.weak(&info.facts);
                }
            }
        });
        head.response.rect.union(line.response.rect)
    }

    /// The glyph for where the step's result stands, and one for its warnings.
    fn state_mark(
        &mut self,
        ui: &mut egui::Ui,
        cx: &PanelContext<'_>,
        step: ObjectId,
        info: &StepInfo,
    ) {
        let strings = cx.strings();
        let weak = ui.visuals().weak_text_color();
        if !matches!(info.state, StepState::Running { .. }) {
            self.running_since.remove(&step);
        }
        let (icon, word, colour) = match info.state {
            StepState::Ready => (glyph::CHECK, ListText::Ready, weak),
            StepState::WaitingFor(_) => (glyph::HOURGLASS, ListText::Waiting, weak),
            StepState::Off => (glyph::BAN, ListText::Off, weak),
            StepState::Unknown => (glyph::QUESTION, ListText::Unknown, weak),
            StepState::Failed(_) => (glyph::FAILED, ListText::Failed, ui.visuals().error_fg_color),
            StepState::Running { .. } => {
                let now = ui.input(|input| input.time);
                let since = *self.running_since.entry(step).or_insert(now);
                if now - since >= BUSY_AFTER_S {
                    let word = strings.text(ListText::Busy);
                    let response = ui.add(egui::Spinner::new());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, word)
                    });
                    response.on_hover_text(word);
                } else {
                    let left = Duration::from_secs_f64(BUSY_AFTER_S - (now - since));
                    ui.ctx().request_repaint_after(left);
                }
                return;
            }
        };
        mark(ui, icon, strings.text(word), colour);
        if info.kept_is_old {
            let colour = ui.visuals().warn_fg_color;
            mark(ui, glyph::WARNING, strings.text(ListText::Outdated), colour);
        }
        for warning in &info.warnings {
            let colour = ui.visuals().warn_fg_color;
            mark(ui, glyph::WARNING, &strings.message(warning), colour);
        }
    }
}

/// The step's own name, else the name of its type.
fn step_name(document: &Document, cx: &PanelContext<'_>, step: ObjectId) -> String {
    let label = text_of(document, step, "label");
    if !label.is_empty() {
        return label.to_owned();
    }
    let catalog = cx.session().editor().catalog();
    document
        .object(step)
        .and_then(|object| catalog.kind(object.kind()))
        .map_or_else(
            || cx.strings().text(ListText::Unknown).to_owned(),
            |kind| kind.label.clone(),
        )
}

/// The button that offers every step type that takes the result of another.
fn add_step(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, model: ObjectId) {
    let catalog = cx.session().editor().catalog();
    let text = cx.strings().text(ListText::AddStep);
    ui.menu_button(text, |ui| {
        let kinds = catalog.kinds().filter(|kind| {
            kind.id.to_string().starts_with("step.")
                && kind.params.get(&super::param("input")).is_some()
        });
        for kind in kinds {
            if ui.button(&kind.label).clicked() {
                let settings = [
                    ("model", Value::Ref(Some(model))),
                    ("kind", Value::Text(kind.id.to_string())),
                ];
                run(cx, "step.add", &settings);
            }
        }
    });
}

/// While a step is dragged, marks where it would go or says at the pointer why it cannot; on
/// release moves it.
fn drop_dragged(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    chain: &[ObjectId],
    drawn: &[(ObjectId, egui::Rect)],
) {
    let Some(dragged) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()) else {
        return;
    };
    let step = dragged.0;
    let Some(pointer) = ui.ctx().pointer_interact_pos() else {
        return;
    };
    if !chain.contains(&step) || !ui.rect_contains_pointer(ui.clip_rect()) {
        return;
    }
    let others: Vec<ObjectId> = chain.iter().copied().filter(|&id| id != step).collect();
    let above = drawn
        .iter()
        .rev()
        .find(|(id, rect)| *id != step && rect.center().y < pointer.y);
    let after = above.map(|&(id, _)| id);
    let number = after.map_or(1, |after| {
        others.iter().take_while(|&&id| id != after).count() + 2
    });
    if chain.get(number - 1) == Some(&step) {
        return;
    }
    let editor = cx.session().editor();
    match scene::check_move_step(editor.document(), editor.catalog(), step, after) {
        Err(why) => refusal_at_pointer(ui, &cx.strings().message(&why)),
        Ok(()) if ui.input(|input| input.pointer.any_released()) => {
            let to = i64::try_from(number).unwrap_or(i64::MAX);
            let settings = [("step", Value::Ref(Some(step))), ("to", Value::Int(to))];
            run(cx, "step.move", &settings);
        }
        Ok(()) => {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let line = above.map_or_else(
                || drawn.first().map(|(_, rect)| rect.top()),
                |(_, rect)| Some(rect.bottom()),
            );
            if let Some(y) = line {
                let stroke = ui.visuals().selection.stroke;
                ui.painter().hline(ui.clip_rect().x_range(), y, stroke);
            }
        }
    }
}
