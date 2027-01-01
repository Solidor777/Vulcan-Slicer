// SPDX-License-Identifier: AGPL-3.0-only
//! The Steps panel: the chain of the selected model.

use std::collections::BTreeMap;
use std::time::Duration;

use vulcan_cmd::{Fix, Problem};
use vulcan_graph::eval::{StepInfo, StepState};
use vulcan_graph::{ObjectId, Value, scene};

use super::problems::fix_button;
use super::{
    ListText, MODEL, command_id, glyph, icon_text, is_kind, mark, message, model_of,
    refusal_at_pointer, row_menu, run, select, switch, text_of, value,
};
use crate::asks::addable_kinds;
use crate::labels::{step_hint, step_name};
use crate::panel_context::{follow_focus, scrolled_rows};
use crate::support::{older_text, work_again_button};
use crate::theme::Role;
use crate::{Icon, PanelContext, PanelView, Strings, Text, labels, theme};

#[cfg(test)]
mod tests;

/// What the right-click menu of a row offers.
const ROW_MENU: [&str; 8] = [
    "step.rename",
    "step.remove",
    "step.set_colour",
    "step.freeze",
    "step.unfreeze",
    "step.add",
    "graph.fold",
    "graph.unfold",
];

/// The widths of the columns of a row, in logical pixels.
const NUMBER_WIDTH: f32 = 14.0;
const SLOT_WIDTH: f32 = 18.0;
const TIME_WIDTH: f32 = 44.0;

/// The columns of `SLOT_WIDTH` after the name that every row has: three switches and the warning.
const SWITCHES: f32 = 4.0;

/// The least width of the name of a row. A narrower panel first leaves out the time, then draws
/// the state mark over the icon.
const NAME_WIDTH: f32 = 90.0;

/// The gap between the columns of a row.
const COLUMN_GAP: f32 = 2.0;

/// The size of the state mark drawn over the icon, and of the box that holds it.
const BADGE_SIZE: f32 = 9.0;

/// How long a step runs before its row shows a spinner, in seconds.
const BUSY_AFTER_S: f64 = 0.3;

/// The dragged step.
struct Dragged(ObjectId);

/// The Steps panel.
#[derive(Default)]
pub(super) struct StepsPanel {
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
        theme::panel(ui, |ui| {
            let Some(model) = model else {
                ui.weak(cx.strings().text(ListText::NoModel));
                return;
            };
            self.chain(ui, cx, model);
        });
    }
}

impl StepsPanel {
    /// Draws the rows of the chain of `model` and what can be done with it.
    fn chain(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>, model: ObjectId) {
        let document = cx.session().editor().document();
        scrolled_rows(ui, |ui| {
            let name = text_of(document, model, "name");
            let heading = cx.strings().format(ListText::StepsOf, &[("name", name)]);
            // One line, cut where the panel ends; the whole text shows on hover.
            ui.add(egui::Label::new(egui::RichText::new(heading).strong()).truncate());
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
                    open = of.is_none_or(|of| fold_heading(ui, cx, of));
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

/// Draws the heading of a folded run of steps and says whether it is open.
fn fold_heading(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, fold: ObjectId) -> bool {
    let session = cx.session();
    let open = session.open_folds().contains(&fold);
    let name = text_of(session.editor().document(), fold, "name");
    let (icon, key) = if open {
        (glyph::CHEVRON_DOWN, ListText::Collapse)
    } else {
        (glyph::CHEVRON_RIGHT, ListText::Expand)
    };
    ui.horizontal(|ui| {
        let label = cx.strings().format(key, &[("name", name)]);
        if switch(ui, icon, &label, None, true).clicked() {
            let settings = [
                ("fold", Value::Ref(Some(fold))),
                ("open", Value::Bool(!open)),
            ];
            run(cx, "graph.open_fold", &settings);
        }
        ui.strong(name);
    });
    open
}

impl StepsPanel {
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
        let mut indent = 0.0;
        let head = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
            let left = ui.cursor().left();
            let grip = ui.add(
                egui::Label::new(icon_text(glyph::GRIP).weak())
                    .selectable(false)
                    .sense(egui::Sense::drag()),
            );
            let grip_name = cx.strings().format(ListText::Drag, &args);
            grip.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &grip_name));
            let grip = grip.on_hover_text(cx.strings().text(ListText::DragHelp));
            grip.dnd_set_drag_payload(Dragged(step));
            cell(ui, NUMBER_WIDTH, egui::Align::Max, |ui| {
                ui.label(&number_text);
            });
            let import = is_kind(document, step, scene::IMPORT);
            let icon = cell(ui, SLOT_WIDTH, egui::Align::Center, |ui| {
                ui.label(icon_text(if import { Icon::OPEN } else { Icon::CUBE }));
                ui.max_rect()
            });
            let selected = session.selected_step() == Some(step);
            // The name takes what is left, so that the columns after it line up in every row.
            let slot = SLOT_WIDTH + COLUMN_GAP;
            let free = ui.available_width() - SWITCHES * slot - COLUMN_GAP;
            let timed = free - slot - TIME_WIDTH - COLUMN_GAP >= NAME_WIDTH;
            let badged = free - slot < NAME_WIDTH;
            let mut room = free;
            if !badged {
                room -= slot;
            }
            if timed {
                room -= TIME_WIDTH + COLUMN_GAP;
            }
            let room = room.max(NAME_WIDTH);
            indent = ui.cursor().left() - left;
            let catalog = session.editor().catalog();
            let name = step_name(document, catalog, cx.strings(), step);
            // A step that takes less than a millisecond has no time worth naming.
            let worth_naming = |time: &Duration| *time >= Duration::from_millis(1);
            let time = info.time.filter(worth_naming).map(|time| {
                let (key, amount) = if time < Duration::from_secs(1) {
                    (ListText::Milliseconds, time.as_millis().to_string())
                } else {
                    (ListText::Seconds, format!("{:.1}", time.as_secs_f64()))
                };
                cx.strings().format(key, &[("time", &amount)])
            });
            let hint = step_hint(document, cx.strings(), step);
            let hover: Vec<&str> = hint.into_iter().chain(time.as_deref()).collect();
            let response = cell(ui, room, egui::Align::Min, |ui| {
                ui.add(
                    egui::Button::selectable(selected, name)
                        .truncate()
                        .sense(egui::Sense::click_and_drag()),
                )
            });
            let response = if hover.is_empty() {
                response
            } else {
                response.on_hover_text(hover.join("\n"))
            };
            follow_focus(&response);
            response.dnd_set_drag_payload(Dragged(step));
            if response.clicked() {
                select(cx, vec![model], Some(step));
            }
            if response.secondary_clicked() && !selected {
                select(cx, vec![model], Some(step));
            }
            row_menu(&response, cx, &ROW_MENU);
            if timed {
                cell(ui, TIME_WIDTH, egui::Align::Max, |ui| {
                    if let Some(time) = &time {
                        ui.weak(time);
                    }
                });
            }
            let hovered = ui.rect_contains_pointer(egui::Rect::from_x_y_ranges(
                ui.clip_rect().x_range(),
                ui.min_rect().y_range(),
            )) || response.has_focus()
                || selected;

            let on = value(document, step, "on") != Some(&Value::Bool(false));
            let key = if on {
                ListText::TurnOff
            } else {
                ListText::TurnOn
            };
            let label = cx.strings().format(key, &args);
            let help = if import {
                message(cx, "step.import_on")
            } else {
                cx.strings().text(ListText::TurnHelp).to_owned()
            };
            ui.add_enabled_ui(!import, |ui| {
                let power = switch(ui, glyph::POWER, &label, Some(on), !on || hovered);
                if power
                    .on_hover_text(&help)
                    .on_disabled_hover_text(&help)
                    .clicked()
                {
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
            let freeze = switch(ui, glyph::SNOWFLAKE, &label, Some(frozen), shown);
            if freeze
                .on_hover_text(cx.strings().text(ListText::FreezeHelp))
                .clicked()
            {
                run(cx, command, &[("step", Value::Ref(Some(step)))]);
            }

            let previewed = session.shown().get(&model) == Some(&step);
            let (label, help) = if previewed {
                let label = cx.strings().text(ListText::ShowFinal).to_owned();
                (label, ListText::ShowFinalHelp)
            } else {
                let label = cx.strings().format(ListText::Preview, &args);
                (label, ListText::PreviewHelp)
            };
            let shown = previewed || hovered;
            let eye = switch(ui, glyph::EYE, &label, Some(previewed), shown);
            if eye.on_hover_text(cx.strings().text(help)).clicked() {
                let settings = [
                    ("model", Value::Ref(Some(model))),
                    ("step", Value::Ref((!previewed).then_some(step))),
                ];
                run(cx, "step.show", &settings);
            }

            cell(ui, SLOT_WIDTH, egui::Align::Center, |ui| {
                warning_mark(ui, cx.strings(), &info);
            });
            if badged {
                let size = egui::Vec2::splat(BADGE_SIZE);
                let corner = egui::Rect::from_min_size(icon.max - size, size);
                let layout = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
                let builder = egui::UiBuilder::new().max_rect(corner).layout(layout);
                let ui = &mut ui.new_child(builder);
                for font in ui.style_mut().text_styles.values_mut() {
                    font.size = BADGE_SIZE;
                }
                ui.spacing_mut().interact_size = size;
                self.state_mark(ui, cx, step, &info, BADGE_SIZE);
            } else {
                cell(ui, SLOT_WIDTH, egui::Align::Center, |ui| {
                    let side = ui.spacing().interact_size.y;
                    self.state_mark(ui, cx, step, &info, side);
                });
            }
        });
        let line = ui.horizontal(|ui| {
            // A long result is cut rather than widen the panel; the whole text shows on hover.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            ui.add_space(indent);
            match &info.state {
                StepState::Failed(why) => {
                    let colour = theme::colour(ui.ctx(), Role::Failed);
                    ui.colored_label(colour, cx.strings().message(why));
                }
                StepState::WaitingFor(from) => {
                    let at = chain.iter().position(|id| id == from);
                    let at = at.map_or_else(
                        || {
                            let catalog = cx.session().editor().catalog();
                            step_name(document, catalog, cx.strings(), *from)
                        },
                        |index| (index + 1).to_string(),
                    );
                    ui.weak(cx.strings().format(Text::WaitingForStep, &[("step", &at)]));
                }
                StepState::Unknown => {
                    ui.weak(cx.strings().text(ListText::Unknown));
                }
                _ => match document.object(step) {
                    Some(object) if is_kind(document, step, scene::PLACE) => {
                        ui.weak(labels::placement_text(cx.strings(), object));
                    }
                    _ => {
                        ui.weak(&info.facts);
                    }
                },
            }
        });
        let mut rect = head.response.rect.union(line.response.rect);
        if info.older_version {
            let button = ui.horizontal(|ui| {
                ui.add_space(indent);
                work_again_button(ui, cx, step);
            });
            rect = rect.union(button.response.rect);
        }
        if matches!(info.state, StepState::Failed(_)) {
            let of_this =
                |problem: &Problem| problem.model == Some(model) && problem.step == Some(step);
            let fixes: Vec<Fix> = cx
                .problems()
                .into_iter()
                .filter(of_this)
                .flat_map(|problem| problem.fixes)
                .collect();
            if !fixes.is_empty() {
                let buttons = ui.horizontal(|ui| {
                    ui.add_space(indent);
                    for fix in &fixes {
                        fix_button(ui, cx, fix);
                    }
                });
                rect = rect.union(buttons.response.rect);
            }
        }
        rect
    }

    /// The glyph for where the step's result stands; a spinner `side` across while it runs.
    fn state_mark(
        &mut self,
        ui: &mut egui::Ui,
        cx: &PanelContext<'_>,
        step: ObjectId,
        info: &StepInfo,
        side: f32,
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
            StepState::Failed(_) => {
                let colour = theme::colour(ui.ctx(), Role::Failed);
                (glyph::FAILED, ListText::Failed, colour)
            }
            StepState::Running { .. } => {
                let now = ui.input(|input| input.time);
                let since = *self.running_since.entry(step).or_insert(now);
                if now - since >= BUSY_AFTER_S {
                    let word = strings.text(ListText::Busy);
                    let response = ui.add(egui::Spinner::new().size(side));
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
    }
}

/// One glyph for everything that is amiss with a step's result, with a line for each.
fn warning_mark(ui: &mut egui::Ui, strings: &Strings, info: &StepInfo) {
    let outdated = info
        .kept_is_old
        .then(|| strings.text(ListText::Outdated).to_owned());
    let warnings = info.warnings.iter().map(|warning| strings.message(warning));
    let older = info.older_version.then(|| older_text(strings).to_owned());
    let lines: Vec<String> = outdated.into_iter().chain(older).chain(warnings).collect();
    if !lines.is_empty() {
        let colour = ui.visuals().warn_fg_color;
        mark(ui, glyph::WARNING, &lines.join("\n"), colour);
    }
}

/// Draws into a column of `width`, with its content at `align`, so that rows line up.
fn cell<R>(
    ui: &mut egui::Ui,
    width: f32,
    align: egui::Align,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    let layout = match align {
        egui::Align::Max => egui::Layout::right_to_left(egui::Align::Center),
        egui::Align::Min => egui::Layout::left_to_right(egui::Align::Center),
        egui::Align::Center => egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
    };
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_min_size(size);
        add(ui)
    })
    .inner
}

/// The button that offers every step type that takes the result of another.
fn add_step(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, model: ObjectId) {
    let catalog = cx.session().editor().catalog();
    let text = cx.strings().text(ListText::AddStep);
    let help = cx.strings().text(ListText::AddStepHelp).to_owned();
    let menu = ui.menu_button(text, |ui| {
        for kind in addable_kinds(catalog) {
            // Join, Subtract and Intersect stand before Skin; each asks for the other model.
            if kind.id.to_string() == scene::SKIN {
                combine_entries(ui, cx);
            }
            if ui.button(&kind.label).clicked() {
                let settings = [
                    ("model", Value::Ref(Some(model))),
                    ("kind", Value::Text(kind.id.to_string())),
                ];
                run(cx, "step.add", &settings);
            }
        }
    });
    menu.response.on_hover_text(help);
}

/// The entries of the three commands that add a Boolean step.
fn combine_entries(ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
    let registry = cx.session().registry();
    for command in ["shape.join", "shape.subtract", "shape.intersect"] {
        let id = command_id(command);
        if let Some(def) = registry.command(&id)
            && ui.button(&def.label).clicked()
        {
            cx.invoke(id);
        }
    }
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
