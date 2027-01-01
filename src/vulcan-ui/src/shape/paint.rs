// SPDX-License-Identifier: AGPL-3.0-only
//! What a step holds of painted areas, and the buttons that paint and clear them.

use vulcan_cmd::Problem;
use vulcan_graph::{Item, ObjectId, Value, built_in_name};

use super::{owner, run, turn_on};
use crate::strings::define_texts;
use crate::{PanelContext, Strings};

define_texts! {
    enum PaintText {
        NoPaint => "shape_panel.no_paint" = "No paint",
        OneStroke => "shape_panel.one_stroke" = "1 stroke",
        /// Placeholder: `count`.
        Strokes => "shape_panel.strokes" = "{count} strokes",
        OneFill => "shape_panel.one_fill" = "1 fill",
        /// Placeholder: `count`.
        Fills => "shape_panel.fills" = "{count} fills",
        Paint => "shape_panel.paint" = "Paint",
        PaintHelp => "shape_panel.paint_help" = "Lets you colour the places on the model with a brush.",
        Clear => "shape_panel.clear" = "Clear",
        ClearHelp => "shape_panel.clear_help" = "Removes all the paint of this step.",
        Shared => "shape_panel.paint_shared"
            = "Lets you colour the places on the model with a brush. All painted area rules of this step use the same paint.",
    }
}

/// The painted area `step` holds.
fn items<'a>(cx: &PanelContext<'a>, step: ObjectId) -> &'a [Item] {
    let object = cx.session().editor().document().object(step);
    match object.and_then(|object| object.value(&built_in_name("paint"))) {
        Some(Value::Items(items)) => items,
        _ => &[],
    }
}

/// How many strokes and fills `items` are, in words.
fn summary(strings: &Strings, items: &[Item]) -> String {
    let parts: Vec<String> = [
        ("stroke", PaintText::OneStroke, PaintText::Strokes),
        ("fill", PaintText::OneFill, PaintText::Fills),
    ]
    .into_iter()
    .filter_map(|(kind, one, many)| {
        match items
            .iter()
            .filter(|item| item.kind.as_str() == kind)
            .count()
        {
            0 => None,
            1 => Some(strings.text(one).to_owned()),
            count => Some(strings.format(many, &[("count", &count.to_string())])),
        }
    })
    .collect();
    if parts.is_empty() {
        strings.text(PaintText::NoPaint).to_owned()
    } else {
        parts.join(", ")
    }
}

/// Says which strokes and fills of `step` moved or lost their place.
fn places(ui: &mut egui::Ui, cx: &PanelContext<'_>, step: ObjectId) {
    let strings = cx.strings();
    let of_paint = |problem: &Problem| {
        let key = problem.text.key().to_string();
        problem.step == Some(step) && (key.contains("stroke") || key.contains("fill"))
    };
    let colour = ui.visuals().warn_fg_color;
    for problem in cx.problems().into_iter().filter(of_paint) {
        ui.colored_label(colour, strings.message(&problem.text));
    }
}

/// The button that selects `step`, shows `workspace` and turns the Paint tool on there.
fn paint_button(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    step: ObjectId,
    workspace: &str,
    help: PaintText,
) {
    let button = ui.button(cx.strings().text(PaintText::Paint));
    if !button.on_hover_text(cx.strings().text(help)).clicked() {
        return;
    }
    let session = cx.session();
    if session.selected_step() != Some(step)
        && let Some(model) = owner(session, step)
    {
        let settings = vec![
            ("objects", Value::RefList(vec![model])),
            ("step", Value::Ref(Some(step))),
        ];
        run(cx, "select.set", settings);
    }
    turn_on(cx, workspace, "paint");
}

/// Draws the painted area of the Skin step `step` as one line, with the buttons Paint and
/// Clear.
pub(crate) fn line(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId) {
    let strings = cx.strings();
    let painted = items(cx, step);
    ui.horizontal_wrapped(|ui| {
        ui.label(summary(strings, painted));
        paint_button(ui, cx, step, "prepare", PaintText::PaintHelp);
        let clear = egui::Button::new(strings.text(PaintText::Clear));
        let clear = ui.add_enabled(!painted.is_empty(), clear);
        let help = strings.text(PaintText::ClearHelp);
        if clear
            .on_hover_text(help)
            .on_disabled_hover_text(help)
            .clicked()
            && let Some(model) = owner(cx.session(), step)
        {
            let settings = vec![
                ("model", Value::Ref(Some(model))),
                ("step", Value::Ref(Some(step))),
            ];
            run(cx, "shape.clear_paint", settings);
        }
    });
    places(ui, cx, step);
}

/// Draws the paint of the Supports step `step` on the card of a painted rule. `rules` is how many
/// painted rules the step has, which all use that paint.
pub(crate) fn on_card(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId, rules: usize) {
    let strings = cx.strings();
    ui.horizontal_wrapped(|ui| {
        ui.label(summary(strings, items(cx, step)));
        let help = if rules > 1 {
            PaintText::Shared
        } else {
            PaintText::PaintHelp
        };
        paint_button(ui, cx, step, "support", help);
    });
    places(ui, cx, step);
}
