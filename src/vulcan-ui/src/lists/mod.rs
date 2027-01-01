// SPDX-License-Identifier: AGPL-3.0-only
//! The list panels: Objects, Steps, History, Issues and Tasks, and what their rows share.

use std::sync::Arc;

use vulcan_cmd::{DockSide, Mod, PanelDef, PanelId, Registrar, RegistryError};
use vulcan_graph::built_in_name as param;
use vulcan_graph::{Document, Message, Object, ObjectId, ParamValues, Value, copies, scene};

use crate::icons::ICON_FAMILY;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::{Icon, PanelContext, PanelView, Strings, UiMod, UiRegistrar, UiRegistryError};

mod history;
pub(crate) mod issues;
mod objects;
pub(crate) mod problems;
mod steps;
mod tasks;

/// The kind of a model record.
const MODEL: &str = "scene.model";
/// The kind of a group record.
const GROUP: &str = "scene.group";

define_texts! {
    pub(crate) enum ListText {
        /// The empty Objects panel.
        DropFiles => "lists.drop_files" = "Drop model files here",
        /// A file being read. Placeholders: `name`, `percent`.
        Reading => "lists.reading" = "{name}  Reading {percent}%",
        Stop => "lists.stop" = "Stop",
        /// Placeholder: `name`.
        Show => "lists.show" = "Show {name}",
        /// Placeholder: `name`.
        Hide => "lists.hide" = "Hide {name}",
        /// Placeholder: `name`.
        Expand => "lists.expand" = "Expand {name}",
        /// Placeholder: `name`.
        Collapse => "lists.collapse" = "Collapse {name}",
        NoModel => "lists.no_model" = "Select a model to see its steps.",
        /// Placeholder: `name`.
        StepsOf => "lists.steps_of" = "Steps of {name}",
        AddStep => "lists.add_step" = "Add step",
        /// Hover text of Add step.
        AddStepHelp => "lists.add_step_help"
            = "Adds something done to the model, such as hollowing it or giving it supports.",
        /// Hover text of the switch that turns a step on or off.
        TurnHelp => "lists.turn_help"
            = "A step that is off is skipped, as if it were not there. You can turn it on again.",
        /// Hover text of the switch that freezes a step.
        FreezeHelp => "lists.freeze_help"
            = "A frozen step keeps its result, even when something before it changes.",
        /// Hover text of the switch that shows the model at one step.
        PreviewHelp => "lists.preview_help" = "Shows the model as it is after this step.",
        /// Hover text of the switch that goes back to the finished model.
        ShowFinalHelp => "lists.show_final_help" = "Shows the finished model again.",
        /// Hover text of the handle that drags a step.
        DragHelp => "lists.drag_help"
            = "Drag up or down to move the step. The order of steps changes the result.",
        /// Hover text of the switch that hides a model.
        HideHelp => "lists.hide_help"
            = "Takes the model out of view. A hidden model is not printed either.",
        /// Hover text of the switch that shows a hidden model.
        ShowHelp => "lists.show_help" = "Puts the model back in view, and into the print.",
        /// Beside a model that another one is cut with.
        Tool => "lists.tool" = "tool",
        /// Placeholder: `number`.
        Drag => "lists.drag" = "Drag step {number}",
        /// Placeholder: `number`.
        TurnOn => "lists.turn_on" = "Turn step {number} on",
        /// Placeholder: `number`.
        TurnOff => "lists.turn_off" = "Turn step {number} off",
        /// Placeholder: `number`.
        Freeze => "lists.freeze" = "Freeze step {number}",
        /// Placeholder: `number`.
        Unfreeze => "lists.unfreeze" = "Unfreeze step {number}",
        /// Placeholder: `number`.
        Preview => "lists.preview" = "Preview step {number}",
        ShowFinal => "lists.show_final" = "Show final",
        Ready => "lists.ready" = "Ready",
        Busy => "lists.busy" = "Busy",
        Waiting => "lists.waiting" = "Waiting",
        Failed => "lists.failed" = "Failed",
        Off => "lists.off" = "Off",
        Unknown => "lists.unknown" = "Unknown step",
        Outdated => "lists.outdated" = "What comes before this frozen step has changed.",
        Seconds => "lists.seconds" = "{time} s",
        Milliseconds => "lists.milliseconds" = "{time} ms",
        OneSideEdit => "lists.one_side_edit" = "1 edit on a side branch",
        /// Placeholder: `count`.
        SideEdits => "lists.side_edits" = "{count} edits on a side branch",
        ClearHistory => "lists.clear_history" = "Clear history",
        /// Placeholders: `model`, `number`, `text`.
        AtStep => "lists.at_step" = "{model}, step {number}: {text}",
        /// Placeholders: `model`, `text`.
        AtModel => "lists.at_model" = "{model}: {text}",
        GoTo => "lists.go_to" = "Go to",
        SharesWithOne => "lists.shares_with_one" = "Shares its steps with 1 model",
        /// Placeholder: `count`.
        SharesWith => "lists.shares_with" = "Shares its steps with {count} models",
        NoTasks => "lists.no_tasks" = "Nothing is running",
        Done => "lists.done" = "Done",
        Stopped => "lists.stopped" = "Stopped",
        SaveAs => "lists.save_as" = "Save as…",
    }
}

mod glyph {
    //! The glyphs the rows use, from the bundled icon font.

    use crate::Icon;

    pub(super) const EYE: Icon = Icon('\u{f06e}');
    pub(super) const EYE_SLASH: Icon = Icon('\u{f070}');
    pub(super) const POWER: Icon = Icon('\u{f011}');
    pub(super) const SNOWFLAKE: Icon = Icon('\u{f2dc}');
    pub(super) const GRIP: Icon = Icon('\u{f58e}');
    pub(super) const CHECK: Icon = Icon('\u{f00c}');
    pub(super) const HOURGLASS: Icon = Icon('\u{f254}');
    pub(super) const FAILED: Icon = Icon('\u{f06a}');
    pub(super) const WARNING: Icon = Icon('\u{f071}');
    pub(super) const BAN: Icon = Icon('\u{f05e}');
    pub(super) const QUESTION: Icon = Icon('\u{f059}');
    pub(super) const CHEVRON_LEFT: Icon = Icon('\u{f053}');
    pub(super) const XMARK: Icon = Icon('\u{f00d}');
    pub(super) const CHEVRON_RIGHT: Icon = Icon('\u{f054}');
    pub(super) const CHEVRON_DOWN: Icon = Icon('\u{f078}');
    pub(super) const GROUP: Icon = Icon('\u{f247}');
    pub(super) const LINK: Icon = Icon('\u{f0c1}');
}

/// The panels of this module: id, English name, the side they dock to and their view.
type Panel = (
    &'static str,
    &'static str,
    DockSide,
    fn() -> Box<dyn PanelView>,
);

const PANELS: [Panel; 5] = [
    ("lists.objects", "Objects", DockSide::Right, || {
        Box::<objects::ObjectsPanel>::default()
    }),
    ("lists.steps", "Steps", DockSide::Right, || {
        Box::<steps::StepsPanel>::default()
    }),
    ("lists.history", "History", DockSide::Right, || {
        Box::<history::HistoryPanel>::default()
    }),
    ("lists.issues", "Issues", DockSide::Bottom, || {
        Box::<issues::IssuesPanel>::default()
    }),
    ("lists.tasks", "Tasks", DockSide::Bottom, || {
        Box::new(tasks::TasksPanel)
    }),
];

/// The Objects, Steps, History, Issues and Tasks panels. It is both the engine mod that
/// registers them and the interface mod that draws them.
#[derive(Debug, Clone, Copy, Default)]
pub struct ListsUiMod;

impl Mod for ListsUiMod {
    fn namespace(&self) -> &str {
        "lists"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        for (id, label, default_dock, _) in PANELS {
            registrar.panel(PanelDef {
                id: panel_id(id),
                label: label.to_owned(),
                default_dock,
            })?;
        }
        Ok(())
    }
}

impl UiMod for ListsUiMod {
    fn namespace(&self) -> &str {
        "lists"
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        for (id, _, _, view) in PANELS {
            registrar.panel_view(&panel_id(id), Arc::new(view))?;
        }
        Ok(())
    }
}

fn panel_id(id: &str) -> PanelId {
    PanelId::parse(id).expect("a built-in panel id is valid")
}

/// Queues a run of the command `command` with the settings named.
fn run(cx: &mut PanelContext<'_>, command: &str, settings: &[(&str, Value)]) {
    let settings: ParamValues = settings
        .iter()
        .map(|(name, value)| (param(name), value.clone()))
        .collect();
    cx.run_command(command_id(command), settings, None);
}

/// The right-click menu of a row, which offers `commands` for what is selected.
fn row_menu(response: &egui::Response, cx: &mut PanelContext<'_>, commands: &[&str]) {
    response.context_menu(|ui| {
        for command in commands {
            cx.command_menu_item(ui, &command_id(command));
        }
    });
}

/// Queues selecting `objects` and `step`.
fn select(cx: &mut PanelContext<'_>, objects: Vec<ObjectId>, step: Option<ObjectId>) {
    let settings = [
        ("objects", Value::RefList(objects)),
        ("step", Value::Ref(step)),
    ];
    run(cx, "select.set", &settings);
}

fn value<'a>(document: &'a Document, id: ObjectId, name: &str) -> Option<&'a Value> {
    document.object(id)?.value(&param(name))
}

fn text_of<'a>(document: &'a Document, id: ObjectId, name: &str) -> &'a str {
    match value(document, id, name) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

pub(crate) fn is_kind(document: &Document, id: ObjectId, kind: &str) -> bool {
    document
        .object(id)
        .is_some_and(|object| kind_is(object, kind))
}

/// Whether `object` is of the kind `kind`.
pub(crate) fn kind_is(object: &Object, kind: &str) -> bool {
    object.kind().to_string() == kind
}

/// The model whose chain holds `step`.
pub(crate) fn model_of(document: &Document, step: ObjectId) -> Option<ObjectId> {
    document
        .objects()
        .map(|object| object.id())
        .filter(|&id| is_kind(document, id, MODEL))
        .find(|&model| scene::steps_of(document, model).contains(&step))
}

/// What the mark of a copy says: how many other models share the steps of `model`. `None` for a
/// model that is no copy and has none.
pub(crate) fn shared_hint(
    strings: &Strings,
    document: &Document,
    model: ObjectId,
) -> Option<String> {
    match copies::set_of(document, model).len().saturating_sub(1) {
        0 => None,
        1 => Some(strings.text(ListText::SharesWithOne).to_owned()),
        others => {
            let count = others.to_string();
            Some(strings.format(ListText::SharesWith, &[("count", &count)]))
        }
    }
}

fn message(cx: &PanelContext<'_>, key: &str) -> String {
    let message = Message::parse(key).expect("a built-in message key is valid");
    cx.strings().message(&message)
}

fn icon_text(icon: Icon) -> egui::RichText {
    egui::RichText::new(icon.0).family(egui::FontFamily::Name(ICON_FAMILY.into()))
}

/// A square button that shows one glyph and is named `label`. The glyph is painted while
/// `shown` holds or the button is hovered or has the keyboard focus, so a row stays quiet and
/// every switch stays reachable. `on` is the state of a switch.
fn switch(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    on: Option<bool>,
    shown: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| match on {
        Some(on) => egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, label),
    });
    if shown || response.hovered() || response.has_focus() {
        let visuals = ui.style().interact(&response);
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                visuals.corner_radius,
                visuals.bg_stroke,
                egui::StrokeKind::Inside,
            );
        }
        let font = egui::FontId::new(12.0, egui::FontFamily::Name(ICON_FAMILY.into()));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon.0,
            font,
            visuals.text_color(),
        );
    }
    response.on_hover_text(label).on_disabled_hover_text(label)
}

/// A glyph that stands for a state, with the word for it as its tooltip and name.
fn mark(ui: &mut egui::Ui, icon: Icon, word: &str, colour: egui::Color32) {
    let response = ui.label(icon_text(icon).color(colour));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, word));
    response.on_hover_text(word);
}

/// Says at the pointer why the drop under it is refused.
fn refusal_at_pointer(ui: &egui::Ui, why: &str) {
    ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
    egui::Tooltip::always_open(
        ui.ctx().clone(),
        ui.layer_id(),
        ui.scope_id().with("refused"),
        egui::PopupAnchor::Pointer,
    )
    .gap(12.0)
    .show(|ui| {
        ui.label(why);
    });
}
