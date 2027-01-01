// SPDX-License-Identifier: AGPL-3.0-only
//! What the settings panel and the lists show of the steps that change a model's shape, and of
//! the models that are attached or that cut another one.

use vulcan_cmd::Session;
use vulcan_graph::scene::{self, BOOLEAN, CUT, HOLES, HOLLOW, MODEL, REPAIR, SKIN};
use vulcan_graph::{
    Document, KindId, Message, Object, ObjectId, ParamDef, ParamType, ParamValues, QualifiedName,
    Value, built_in_name,
};

use crate::PanelContext;
use crate::asks::has_other_model;
use crate::editors::with_help;
use crate::graph::name_of;
use crate::lists::{kind_is, model_of};
use crate::shell_mod::{CMD_WORKSPACE, command_id};
use crate::strings::define_texts;
use crate::support::cards;
use crate::view3d::NO_OTHER_MODEL;

pub(crate) mod fills;
pub(crate) mod holes;
pub(crate) mod paint;
#[cfg(test)]
mod tests;

define_texts! {
    enum ShapeText {
        /// Placeholder: `name`.
        AttachedTo => "shape_panel.attached_to" = "Attached to {name}",
        Detach => "shape_panel.detach" = "Detach",
        /// Placeholder: `name`.
        Cuts => "shape_panel.cuts" = "Cuts {name}. It is not printed.",
        PrintToo => "shape_panel.print_too" = "Print it too",
        GoTo => "shape_panel.go_to" = "Go to",
        Change => "shape_panel.change" = "Change",
        CutterGone => "shape_panel.cutter_gone" = "The model it cuts with is gone.",
        /// Placeholder: `name`.
        NoPlugs => "shape_panel.no_plugs"
            = "Empty: the Drain holes step of {name}, or every plug in it, is switched off.",
        NewSeed => "shape_panel.new_seed" = "New seed",
        NewSeedHelp => "shape_panel.new_seed_help" = "Makes the rough surface in a new random way.",
        PrintTooHelp => "shape_panel.print_too_help"
            = "Adds a copy of the other model beside this one, so that it prints too.",
        GoToHelp => "shape_panel.go_to_help" = "Selects the other model.",
        ChangeHelp => "shape_panel.change_help" = "Click another model in the view to use it here.",
        LayOnCut => "shape_panel.lay_on_cut" = "Lay on cut",
        LayOnCutHelp => "shape_panel.lay_on_cut_help"
            = "Turns the half so the cut face rests on the plate.",
        MovePlane => "shape_panel.move_plane" = "Move the plane",
        MovePlaneHelp => "shape_panel.move_plane_help"
            = "Shows the cut in the view, where you can drag and tilt it.",
    }
}

/// Queues the command `id` with the settings named.
fn run(cx: &mut PanelContext<'_>, id: &str, settings: Vec<(&str, Value)>) {
    cx.run_command(command_id(id), values(settings), None);
}

fn values(settings: Vec<(&str, Value)>) -> ParamValues {
    settings
        .into_iter()
        .map(|(name, value)| (built_in_name(name), value))
        .collect()
}

/// Queues showing `workspace`, where the tool `tool` of the 3D view works, and turning it on.
fn turn_on(cx: &mut PanelContext<'_>, workspace: &str, tool: &str) {
    let workspace = Value::Choice(workspace.to_owned());
    run(cx, CMD_WORKSPACE, vec![("workspace", workspace)]);
    run(
        cx,
        "view.tool",
        vec![("tool", Value::Choice(tool.to_owned()))],
    );
}

fn value<'a>(object: &'a Object, name: &str) -> Option<&'a Value> {
    object.value(&built_in_name(name))
}

fn choice<'a>(object: &'a Object, name: &str) -> &'a str {
    match value(object, name) {
        Some(Value::Choice(choice)) => choice,
        _ => "",
    }
}

/// The model a command on `step` is run for: the one selected last when its chain holds the step,
/// else the first model whose chain does.
pub(crate) fn owner(session: &Session, step: ObjectId) -> Option<ObjectId> {
    let document = session.editor().document();
    session
        .selection()
        .primary()
        .filter(|&model| scene::steps_of(document, model).contains(&step))
        .or_else(|| model_of(document, step))
}

/// The Boolean steps that are on and cut with `tool`, each with its model.
fn cuts(document: &Document, tool: ObjectId) -> Vec<(ObjectId, ObjectId)> {
    let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    let with = Value::Ref(Some(tool));
    let mut found = Vec::new();
    for model in document.objects_of_kind(&kind) {
        for step in scene::steps_of(document, model.id()) {
            let cutting = document.object(step).is_some_and(|step| {
                kind_is(step, BOOLEAN)
                    && value(step, "on") != Some(&Value::Bool(false))
                    && value(step, "with") == Some(&with)
            });
            if cutting {
                found.push((model.id(), step));
            }
        }
    }
    found
}

/// The settings of the items of the kind `item` that the setting `setting` of `object` holds.
fn item_defs<'a>(
    session: &'a Session,
    object: &Object,
    setting: &str,
    item: &str,
) -> &'a [ParamDef] {
    let def = session
        .editor()
        .catalog()
        .kind(object.kind())
        .and_then(|kind| kind.params.get(&built_in_name(setting)));
    let Some(ParamType::Items { kinds, .. }) = def.map(|def| &def.ty) else {
        return &[];
    };
    let kind = kinds.iter().find(|kind| kind.id.as_str() == item);
    kind.map_or(&[], |kind| kind.params.defs())
}

/// Whether the settings panel leaves out the setting `name` of `object`, because what the step is
/// set to does not use it.
pub(crate) fn unused(object: &Object, name: &str) -> bool {
    if kind_is(object, HOLLOW) {
        matches!(name, "cell" | "amount") && choice(object, "pattern") == "none"
    } else if kind_is(object, BOOLEAN) {
        name == "clearance" && choice(object, "do") != "subtract"
    } else if kind_is(object, REPAIR) {
        if value(object, "rebuild") == Some(&Value::Bool(true)) {
            !matches!(name, "rebuild" | "fineness")
        } else {
            name == "fineness"
        }
    } else if kind_is(object, SKIN) {
        let pattern = choice(object, "pattern");
        match name {
            "point" => pattern != "classic",
            "feature" => !matches!(pattern, "perlin" | "billow" | "ridged" | "cells"),
            "detail" => !matches!(pattern, "perlin" | "billow" | "ridged"),
            "roughness" => !matches!(pattern, "perlin" | "billow"),
            "wave" | "shift" | "every" => pattern != "ripple",
            "seed" => pattern == "ripple",
            _ => false,
        }
    } else {
        false
    }
}

/// Whether the setting `name` of `object` is one of the two that place the plane of a Cut.
pub(crate) fn places_plane(object: &Object, name: &str) -> bool {
    kind_is(object, CUT) && matches!(name, "at" | "normal")
}

/// Draws the button that stands under the field of the setting `name` of the step `step`, if it
/// has one.
pub(crate) fn under_field(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    step: ObjectId,
    name: &str,
) {
    let session = cx.session();
    let strings = cx.strings();
    let Some(object) = session.editor().document().object(step) else {
        return;
    };
    if name == "seed" && kind_is(object, SKIN) {
        if ui
            .button(strings.text(ShapeText::NewSeed))
            .on_hover_text(strings.text(ShapeText::NewSeedHelp))
            .clicked()
            && let Some(&Value::Int(seed)) = value(object, "seed")
        {
            let settings = vec![
                ("step", Value::Ref(Some(step))),
                ("name", Value::Text("seed".to_owned())),
                ("value", Value::Int(seed.saturating_add(1))),
            ];
            run(cx, "step.set", settings);
        }
    } else if name == "clearance"
        && kind_is(object, BOOLEAN)
        && let Some(model) = owner(session, step)
    {
        print_too(ui, cx, model, step);
    }
}

fn print_too(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, model: ObjectId, step: ObjectId) {
    let button = ui.button(cx.strings().text(ShapeText::PrintToo));
    if button
        .on_hover_text(cx.strings().text(ShapeText::PrintTooHelp))
        .clicked()
    {
        let settings = vec![
            ("model", Value::Ref(Some(model))),
            ("step", Value::Ref(Some(step))),
        ];
        run(cx, "shape.print_too", settings);
    }
}

/// Draws the other model of the Boolean step `step`, with the buttons that go to it and change it.
pub(crate) fn with_row(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId) {
    let session = cx.session();
    let strings = cx.strings();
    let document = session.editor().document();
    let with = match document.object(step).and_then(|step| value(step, "with")) {
        Some(&Value::Ref(Some(with))) => document.object(with).map(|_| with),
        _ => None,
    };
    ui.horizontal_wrapped(|ui| {
        match with {
            Some(with) => {
                ui.label(name_of(session, with));
                if ui
                    .button(strings.text(ShapeText::GoTo))
                    .on_hover_text(strings.text(ShapeText::GoToHelp))
                    .clicked()
                {
                    let settings = vec![
                        ("objects", Value::RefList(vec![with])),
                        ("step", Value::Ref(None)),
                    ];
                    run(cx, "select.set", settings);
                }
            }
            None => {
                let colour = ui.visuals().warn_fg_color;
                ui.colored_label(colour, strings.text(ShapeText::CutterGone));
            }
        }
        let other = owner(session, step).is_some_and(|model| has_other_model(document, model));
        let change = ui.add_enabled(other, egui::Button::new(strings.text(ShapeText::Change)));
        let key = QualifiedName::parse(NO_OTHER_MODEL).expect("a built-in message key is valid");
        let why = strings.message(&Message::new(key));
        let change = change.on_hover_text(strings.text(ShapeText::ChangeHelp));
        if change.on_disabled_hover_text(why).clicked() {
            cx.invoke(command_id("shape.set_tool"));
        }
    });
}

/// Draws the buttons of a Cut step.
pub(crate) fn cut_buttons(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId) {
    let session = cx.session();
    let strings = cx.strings();
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(strings.text(ShapeText::LayOnCut))
            .on_hover_text(strings.text(ShapeText::LayOnCutHelp))
            .clicked()
            && let Some(model) = owner(session, step)
        {
            let settings = vec![("model", Value::Ref(Some(model)))];
            run(cx, "shape.lay_on_cut", settings);
        }
        if ui
            .button(strings.text(ShapeText::MovePlane))
            .on_hover_text(strings.text(ShapeText::MovePlaneHelp))
            .clicked()
        {
            turn_on(cx, "prepare", "cut");
        }
    });
}

/// The model whose plugs `model` holds, when no drain hole there has a plug now, so that `model`
/// is empty.
fn without_plugs(document: &Document, model: ObjectId) -> Option<ObjectId> {
    let holes = scene::steps_of(document, model).into_iter().find(|&step| {
        document
            .object(step)
            .is_some_and(|step| kind_is(step, HOLES))
            && scene::other_models(document, step).contains(&model)
    })?;
    let step = document.object(holes)?;
    let plugged = value(step, "on") != Some(&Value::Bool(false))
        && matches!(value(step, "holes"), Some(Value::Items(holes)) if holes.iter().any(|hole| {
            hole.on && hole.values.get(&built_in_name("plug")) == Some(&Value::Bool(true))
        }));
    if plugged {
        return None;
    }
    let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    let mut models = document.objects_of_kind(&kind).map(Object::id);
    models.find(|&other| other != model && scene::steps_of(document, other).contains(&holes))
}

/// Draws what the model `model` is to others: where it is attached, what it cuts and whose plugs
/// it is left without.
pub(crate) fn model_notes(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, model: ObjectId) {
    attachment(ui, cx, model);
    let session = cx.session();
    let strings = cx.strings();
    if let Some(drilled) = without_plugs(session.editor().document(), model) {
        let name = name_of(session, drilled);
        ui.label(strings.format(ShapeText::NoPlugs, &[("name", &name)]));
    }
    for (cut, step) in cuts(session.editor().document(), model) {
        ui.push_id(step, |ui| {
            ui.horizontal_wrapped(|ui| {
                let name = name_of(session, cut);
                ui.label(strings.format(ShapeText::Cuts, &[("name", &name)]));
                print_too(ui, cx, cut, step);
            });
        });
    }
}

/// Draws the attachment of `model`, when it has one: the other model, the turn, the gap and the
/// button that takes it away.
fn attachment(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, model: ObjectId) {
    let session = cx.session();
    let strings = cx.strings();
    let Some(object) = session.editor().document().object(model) else {
        return;
    };
    let item = match value(object, "attach") {
        Some(Value::Items(items)) => items.first(),
        _ => None,
    };
    let (Some(item), Some(&Value::Ref(Some(parent)))) = (item, value(object, "parent")) else {
        return;
    };
    let name = name_of(session, parent);
    ui.label(strings.format(ShapeText::AttachedTo, &[("name", &name)]));
    for def in item_defs(session, object, "attach", "point") {
        let setting = def.name.as_str();
        if !matches!(setting, "turn" | "distance") {
            continue;
        }
        ui.horizontal(|ui| {
            with_help(ui.label(&def.label), &def.help);
            if let Some((value, gesture)) = cards::field(ui, strings, def, item, &def.label) {
                let settings = values(vec![
                    ("model", Value::Ref(Some(model))),
                    (setting, Value::List(vec![value])),
                ]);
                cx.run_command(command_id("object.set_attach"), settings, gesture);
            }
        });
    }
    if ui.button(strings.text(ShapeText::Detach)).clicked() {
        let settings = vec![("objects", Value::RefList(vec![model]))];
        run(cx, "object.detach", settings);
    }
}
