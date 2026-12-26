// SPDX-License-Identifier: AGPL-3.0-only
//! The list of the drain holes of a step, and which hole of it is selected.

use vulcan_cmd::Problem;
use vulcan_graph::{GestureId, Item, ObjectId, Value, built_in_name};

use super::{item_defs, owner, run, turn_on, values};
use crate::PanelContext;
use crate::editors::take_cancelled_gestures;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::support::cards;
use crate::view3d::{HoleRef, pick_hole, picked_hole};

define_texts! {
    enum HoleText {
        NoHoles => "shape_panel.no_holes" = "No holes yet",
        /// Placeholder: `number`.
        Hole => "shape_panel.hole" = "Hole {number}",
        /// Placeholders: `setting`, `number`.
        Setting => "shape_panel.hole_setting" = "{setting} of hole {number}",
    }
}

/// Whether `problem` is about the hole with the number `number`.
fn is_about(problem: &Problem, number: u32) -> bool {
    ["number", "hole"].into_iter().any(|arg| {
        problem.text.args().get(&built_in_name(arg)) == Some(&Value::Int(i64::from(number)))
    })
}

/// Draws the holes of the Drain holes step `step`, one row each.
pub(crate) fn list(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId) {
    let session = cx.session();
    let strings = cx.strings();
    let Some(object) = session.editor().document().object(step) else {
        return;
    };
    let items = match object.value(&built_in_name("holes")) {
        Some(Value::Items(items)) => items.as_slice(),
        _ => &[],
    };
    if items.is_empty() {
        ui.weak(strings.text(HoleText::NoHoles));
        return;
    }
    let problems: Vec<Problem> = cx
        .problems()
        .into_iter()
        .filter(|problem| problem.step == Some(step))
        .collect();
    let defs = item_defs(session, object, "holes", "hole");
    let picked = picked_hole(ui.ctx(), session).filter(|hole| hole.step == step);
    for item in items {
        ui.push_id(item.number, |ui| row(ui, cx, step, item, defs, picked));
        let colour = ui.visuals().warn_fg_color;
        for problem in problems
            .iter()
            .filter(|problem| is_about(problem, item.number))
        {
            ui.colored_label(colour, strings.message(&problem.text));
        }
    }
    for gesture in take_cancelled_gestures(ui.ctx()) {
        cx.cancel_gesture(gesture);
    }
}

/// Draws one hole: its number, width, shape and plug.
fn row(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    step: ObjectId,
    item: &Item,
    defs: &[vulcan_graph::ParamDef],
    picked: Option<HoleRef>,
) {
    let session = cx.session();
    let strings = cx.strings();
    let number = item.number.to_string();
    ui.horizontal_wrapped(|ui| {
        let selected = picked.is_some_and(|hole| hole.item == item.number);
        let title = strings.format(HoleText::Hole, &[("number", &number)]);
        if ui.selectable_label(selected, title).clicked()
            && let Some(model) = owner(session, step)
        {
            let item = item.number;
            pick_hole(ui.ctx(), session, HoleRef { model, step, item });
            // The view marks the picked hole while its tool is on.
            turn_on(cx, "prepare", "drain_hole");
        }
        let round = item.values.get(&built_in_name("round")) == Some(&Value::Bool(true));
        for def in defs {
            let setting = def.name.as_str();
            if setting == "spot" || (setting == "sides" && round) {
                continue;
            }
            let args = [("setting", def.label.as_str()), ("number", &number)];
            let name = strings.format(HoleText::Setting, &args);
            ui.label(&def.label);
            if let Some((value, gesture)) = cards::field(ui, strings, def, item, &name) {
                write(cx, step, item.number, setting, value, gesture);
            }
        }
    });
}

/// Queues giving the setting `setting` of the hole `number` the value `value`.
fn write(
    cx: &mut PanelContext<'_>,
    step: ObjectId,
    number: u32,
    setting: &str,
    value: Value,
    gesture: Option<GestureId>,
) {
    let target = vec![
        ("step", Value::Ref(Some(step))),
        ("item", Value::Int(i64::from(number))),
    ];
    // A plug also makes or deletes the model of the plugs, which its own command does.
    if setting == "plug" {
        if let Some(model) = owner(cx.session(), step) {
            let mut settings = target;
            settings.push(("model", Value::Ref(Some(model))));
            settings.push(("on", value));
            run(cx, "shape.set_plug", settings);
        }
        return;
    }
    let mut settings = target;
    settings.push(("setting", Value::Text("holes".to_owned())));
    settings.push(("name", Value::Text(setting.to_owned())));
    settings.push(("value", value));
    cx.run_command(command_id("step.set_item"), values(settings), gesture);
}
