// SPDX-License-Identifier: GPL-3.0-only
//! The settings panel: the settings of the selected step, else of the selected objects.
//!
//! A setting that differs from its default is bold, with the default beside it and an arrow
//! that reverts to it. Every change runs a command.

use vulcan_cmd::CommandId;
use vulcan_graph::{
    GestureId, Object, ObjectId, ParamDef, ParamName, ParamType, ParamValues, Unit, Value,
};

use crate::editors::{
    EditorEnv, FieldValue, ParamEdit, Suffix, common_params, is_editable, names_its_axes,
    show_field_with, take_cancelled_gestures,
};
use crate::icons::ICON_FAMILY;
use crate::panel_context::{follow_focus, scrolled_rows};
use crate::property_heading::rows_by_property;
use crate::units::{DECIMALS, display_number, suffix, to_display};
use crate::{Icon, PanelContext, PanelView, Strings, Text};

#[cfg(test)]
mod tests;

/// The settings that have their own switches and commands, or that the program keeps for itself.
const HIDDEN: [&str; 10] = [
    "label",
    "on",
    "fold",
    "node",
    "version",
    "frozen",
    "kept_meshes",
    "kept_frames",
    "kept_key",
    "offset",
];

/// The view of the settings panel.
pub(crate) struct PropertiesView;

impl PanelView for PropertiesView {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let session = cx.session();
        let shown = match session.selected_step() {
            Some(step) => vec![step],
            None => session.selection().ids().to_vec(),
        };
        scrolled_rows(ui, |ui| object_fields(ui, cx, &shown));
    }
}

/// The command that writes a setting.
#[derive(Clone, Copy)]
enum Writer {
    Step(ObjectId),
    Name(ObjectId),
    Visible,
    Colour,
}

impl Writer {
    /// The writer of the setting `name` of `objects`, or `None` when no command sets it.
    fn of(objects: &[&Object], name: &str) -> Option<Writer> {
        let is_step = |object: &&Object| object.kind().to_string().starts_with("step.");
        match objects {
            [step] if is_step(step) => Some(Writer::Step(step.id())),
            _ if objects.iter().any(is_step) => None,
            [object] if name == "name" => Some(Writer::Name(object.id())),
            _ if name == "visible" => Some(Writer::Visible),
            _ if name == "colour" => Some(Writer::Colour),
            _ => None,
        }
    }

    fn command(self) -> CommandId {
        let id = match self {
            Writer::Step(_) => "step.set",
            Writer::Name(_) => "object.rename",
            Writer::Visible => "object.set_visible",
            Writer::Colour => "object.set_colour",
        };
        CommandId::parse(id).expect("a built-in command id is valid")
    }

    /// The settings of the command that gives `setting` of `objects` the value `value`.
    fn settings(self, objects: &[ObjectId], setting: &ParamName, value: Value) -> ParamValues {
        let param = |name: &str| ParamName::new(name).expect("a built-in name is valid");
        let pairs = match self {
            Writer::Step(step) => vec![
                (param("step"), Value::Ref(Some(step))),
                (param("name"), Value::Text(setting.as_str().to_owned())),
                (param("value"), value),
            ],
            Writer::Name(object) => vec![
                (param("object"), Value::Ref(Some(object))),
                (setting.clone(), value),
            ],
            Writer::Visible | Writer::Colour => vec![
                (param("objects"), Value::RefList(objects.to_vec())),
                (setting.clone(), value),
            ],
        };
        pairs.into_iter().collect()
    }
}

/// The value an edit leaves, starting from `current`; `None` when there is nothing to start from.
fn edited(edit: ParamEdit, current: Option<&Value>) -> Option<Value> {
    let (axis, number) = match edit {
        ParamEdit::Set(value) => return Some(value),
        ParamEdit::PointX(x) | ParamEdit::AngleX(x) => (0, x),
        ParamEdit::PointY(y) | ParamEdit::AngleY(y) => (1, y),
        ParamEdit::PointZ(z) | ParamEdit::AngleZ(z) => (2, z),
    };
    let mut value = current?.clone();
    if let Value::Point3(vector) | Value::Rotation(vector) = &mut value {
        vector[axis] = number;
    }
    Some(value)
}

/// A default value as the panel writes it beside a changed setting.
fn default_text(def: &ParamDef, value: &Value, strings: &Strings) -> String {
    let triple = |vector: glam::DVec3, unit: Unit| {
        let [x, y, z] = vector.to_array().map(|number| to_display(unit, number));
        format!("{x:.p$} {y:.p$} {z:.p$} {}", suffix(unit), p = DECIMALS)
    };
    match value {
        Value::Bool(true) => strings.text(Text::FieldOn).to_owned(),
        Value::Bool(false) => strings.text(Text::FieldOff).to_owned(),
        Value::Int(number) => number.to_string(),
        Value::Number { value, unit } => display_number(*unit, *value),
        Value::Point3(vector) => triple(*vector, Unit::Millimetre),
        Value::Rotation(vector) => triple(*vector, Unit::Radian),
        Value::Text(text) if !text.is_empty() => text.clone(),
        Value::Choice(id) => match &def.ty {
            ParamType::Choice { options } => options
                .iter()
                .find(|option| option.id == *id)
                .map_or_else(|| id.clone(), |option| option.label.clone()),
            _ => id.clone(),
        },
        _ => strings.text(Text::FieldNone).to_owned(),
    }
}

/// Draws the settings the objects `ids` share, and queues a command for each change.
pub(crate) fn object_fields(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, ids: &[ObjectId]) {
    let mut focus_wanted = cx.take_focus_request();
    let session = cx.session();
    let strings = cx.strings();
    let document = session.editor().document();
    let objects: Vec<&Object> = ids.iter().filter_map(|id| document.object(*id)).collect();
    let existing: Vec<ObjectId> = objects.iter().map(|object| object.id()).collect();
    let Some(first) = objects.first() else {
        ui.label(strings.text(Text::PropertiesNothingSelected));
        return;
    };
    let catalog = session.registry().catalog();
    let kind = catalog.kind(first.kind());
    let title = if objects.len() == 1 {
        kind.map_or_else(|| first.kind().to_string(), |schema| schema.label.clone())
    } else {
        let count = objects.len().to_string();
        strings.format(Text::PropertiesObjects, &[("count", &count)])
    };
    ui.heading(title);
    let is_step = first.kind().to_string().starts_with("step.");
    let shown: Vec<&ParamDef> = common_params(&objects, catalog)
        .into_iter()
        .filter(|def| {
            let name = def.name.as_str();
            // A step's colour has its own command; an object's is set here.
            is_editable(&def.ty) && !HIDDEN.contains(&name) && !(is_step && name == "colour")
        })
        .collect();
    let properties = kind
        .map(|schema| rows_by_property(&schema.params, &shown))
        .unwrap_or_default();
    let headed = properties.len() > 1;
    egui::Grid::new(("object_fields", first.id()))
        .num_columns(3)
        .show(ui, |ui| {
            for (group, defs) in properties {
                if headed {
                    ui.weak(&group.label);
                    ui.end_row();
                }
                for def in defs {
                    let writer = Writer::of(&objects, def.name.as_str());
                    let enabled =
                        writer.is_some_and(|writer| session.is_enabled(&writer.command()));
                    let env = EditorEnv { strings, enabled };
                    let values: Vec<&Value> = objects
                        .iter()
                        .filter_map(|object| object.value(&def.name))
                        .collect();
                    let value = FieldValue::from_values(&values);
                    let default = def
                        .default
                        .as_ref()
                        .filter(|default| enabled && values.iter().any(|value| value != default));
                    let name = def.label.as_str();
                    let unit = match def.ty {
                        ParamType::Point3 => Some(Unit::Millimetre),
                        ParamType::Rotation => Some(Unit::Radian),
                        _ => None,
                    };
                    let shown_name = unit.map_or_else(
                        || name.to_owned(),
                        |unit| {
                            let args = [("name", name), ("unit", suffix(unit))];
                            strings.format(Text::FieldRowUnit, &args)
                        },
                    );
                    let mut text = egui::RichText::new(shown_name);
                    if default.is_some() {
                        text = text.strong();
                    }
                    let label = ui.label(text);
                    let (change, response) = show_field_with(ui, def, &value, &env, Suffix::Hidden);
                    if !names_its_axes(&def.ty) {
                        response.clone().labelled_by(label.id).accessible_name(name);
                    }
                    follow_focus(&response);
                    if focus_wanted && enabled {
                        response.request_focus();
                        focus_wanted = false;
                    }
                    let mut write = |edit: ParamEdit, gesture: Option<GestureId>| {
                        let current = values.first().copied();
                        if let (Some(writer), Some(value)) = (writer, edited(edit, current)) {
                            let settings = writer.settings(&existing, &def.name, value);
                            cx.run_command(writer.command(), settings, gesture);
                        }
                    };
                    if let Some(change) = change {
                        write(change.edit, change.gesture);
                    }
                    if let Some(default) = default {
                        ui.horizontal(|ui| {
                            ui.weak(default_text(def, default, strings));
                            let family = egui::FontFamily::Name(ICON_FAMILY.into());
                            let arrow = egui::RichText::new(Icon::UNDO.0).family(family);
                            let reset = strings.format(Text::PropertiesReset, &[("name", name)]);
                            let response = ui
                                .button(arrow)
                                .on_hover_text(&reset)
                                .accessible_name(&reset);
                            follow_focus(&response);
                            if response.clicked() {
                                write(ParamEdit::Set(default.clone()), None);
                            }
                        });
                    }
                    ui.end_row();
                }
            }
        });
    for gesture in take_cancelled_gestures(ui.ctx()) {
        cx.cancel_gesture(gesture);
    }
}
