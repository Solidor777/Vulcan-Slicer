// SPDX-License-Identifier: AGPL-3.0-only
//! The list of the fills of a step, and which fill of it is chosen.

use vulcan_cmd::Session;
use vulcan_graph::{Item, ObjectId, Value, built_in_name};

use super::holes::{rows, setting_fields};
use super::{item_defs, run};
use crate::PanelContext;
use crate::shell_mod::command_id;
use crate::strings::define_texts;

define_texts! {
    enum FillText {
        NoFills => "shape_panel.no_fills" = "No fills yet",
        /// Placeholder: `number`.
        Fill => "shape_panel.fill" = "Fill {number}",
        /// Placeholder: `number`.
        On => "shape_panel.fill_on" = "Fill {number} on",
        /// Placeholders: `setting`, `number`.
        Setting => "shape_panel.fill_setting" = "{setting} of fill {number}",
        Remove => "shape_panel.fill_remove" = "Remove",
        /// Placeholder: `number`.
        RemoveNamed => "shape_panel.fill_remove_named" = "Remove fill {number}",
        FillHelp => "shape_panel.fill_help" = "Chooses this fill, which Delete then takes out.",
        OnHelp => "shape_panel.fill_on_help" = "Switches this fill on or off.",
        RemoveHelp => "shape_panel.fill_remove_help" = "Takes this fill out of the step.",
    }
}

/// The chosen fill, which the list marks and Delete takes out. It holds while the project, the
/// model selected last and the selected step stay as they were and the step lists it.
#[derive(Clone, Copy)]
struct Chosen {
    project: u64,
    model_selected: Option<ObjectId>,
    step_selected: Option<ObjectId>,
    step: ObjectId,
    item: u32,
}

fn chosen_id() -> egui::Id {
    egui::Id::unique("shape.chosen_fill")
}

fn fills(session: &Session, step: ObjectId) -> &[Item] {
    let object = session.editor().document().object(step);
    match object.and_then(|object| object.value(&built_in_name("fills"))) {
        Some(Value::Items(items)) => items,
        _ => &[],
    }
}

fn choose(ctx: &egui::Context, session: &Session, step: ObjectId, item: u32) {
    let chosen = Chosen {
        project: session.project(),
        model_selected: session.selection().primary(),
        step_selected: session.selected_step(),
        step,
        item,
    };
    ctx.data_mut(|data| data.insert_temp(chosen_id(), chosen));
}

/// The step and the number of the chosen fill, forgetting one that no longer holds.
pub(crate) fn chosen_fill(ctx: &egui::Context, session: &Session) -> Option<(ObjectId, u32)> {
    let chosen = ctx.data(|data| data.get_temp::<Chosen>(chosen_id()))?;
    let holds = chosen.project == session.project()
        && chosen.model_selected == session.selection().primary()
        && chosen.step_selected == session.selected_step()
        && fills(session, chosen.step)
            .iter()
            .any(|item| item.number == chosen.item);
    if !holds {
        ctx.data_mut(|data| data.remove::<Chosen>(chosen_id()));
    }
    holds.then_some((chosen.step, chosen.item))
}

/// Draws the fills of the Fill hollow step `step`, one row each.
pub(crate) fn list(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId) {
    let session = cx.session();
    let strings = cx.strings();
    let Some(object) = session.editor().document().object(step) else {
        return;
    };
    let items = fills(session, step);
    if items.is_empty() {
        ui.weak(strings.text(FillText::NoFills));
        return;
    }
    let defs = item_defs(session, object, "fills", "fill");
    let chosen = chosen_fill(ui.ctx(), session).filter(|chosen| chosen.0 == step);
    rows(ui, cx, step, items, |ui, cx, item| {
        let number = item.number.to_string();
        let of_number = [("number", number.as_str())];
        let target = |more: (&'static str, Value)| {
            vec![
                ("step", Value::Ref(Some(step))),
                ("setting", Value::Text("fills".to_owned())),
                ("item", Value::Int(i64::from(item.number))),
                more,
            ]
        };
        ui.horizontal_wrapped(|ui| {
            let selected = chosen.is_some_and(|chosen| chosen.1 == item.number);
            let title = strings.format(FillText::Fill, &of_number);
            let title = ui
                .selectable_label(selected, title)
                .on_hover_text(strings.text(FillText::FillHelp));
            if title.clicked() {
                choose(ui.ctx(), session, step, item.number);
            }
            let mut on = item.on;
            let name = strings.format(FillText::On, &of_number);
            let switch = ui
                .checkbox(&mut on, "")
                .on_hover_text(strings.text(FillText::OnHelp));
            if switch.accessible_name(name).changed() {
                run(cx, "step.switch_item", target(("on", Value::Bool(on))));
            }
            let name = |setting: &str| {
                let args = [("setting", setting), ("number", number.as_str())];
                strings.format(FillText::Setting, &args)
            };
            let changes = setting_fields(ui, strings, defs, item, |_| false, name);
            for (setting, value, gesture) in changes {
                let mut settings = target(("name", Value::Text(setting.to_owned())));
                settings.push(("value", value));
                cx.run_command(
                    command_id("step.set_item"),
                    super::values(settings),
                    gesture,
                );
            }
            let name = strings.format(FillText::RemoveNamed, &of_number);
            if ui
                .button(strings.text(FillText::Remove))
                .on_hover_text(strings.text(FillText::RemoveHelp))
                .accessible_name(name)
                .clicked()
            {
                let settings = vec![
                    ("step", Value::Ref(Some(step))),
                    ("setting", Value::Text("fills".to_owned())),
                    ("item", Value::Int(i64::from(item.number))),
                ];
                run(cx, "step.remove_item", settings);
            }
        });
    });
}
