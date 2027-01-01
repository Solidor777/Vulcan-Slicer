// SPDX-License-Identifier: GPL-3.0-only
//! Schema field editors: one egui editor for each parameter type, with the display-unit
//! conversion, the mixed-value display and the drag gestures the property panel needs.
//!
//! An editor reads a [`FieldValue`] and returns a [`ParamChange`] only when the user changed the
//! value. It never writes to a document: the caller turns a change into a command.

use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use egui::color_picker::{Alpha, color_edit_button_srgba, color_picker_color32};
use egui::text::{CCursor, CCursorRange};
use egui::{Checkbox, Color32, ComboBox, DragValue, Id, Key, Response, TextEdit, Ui};
use glam::DVec3;
use vulcan_graph::{Catalog, ChoiceOption, GestureId, Object, ParamDef, ParamType, Unit, Value};

use crate::arithmetic::{evaluate, evaluate_whole};
use crate::shortcuts::claim_escape;
use crate::theme::{self, Role};
use crate::units::{self, display_number, from_display, rounded, suffix, to_display};
use crate::{Strings, Text};

#[cfg(test)]
mod tests;

/// The value of one parameter across a selection of objects.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    /// Every object has this value.
    Single(Value),
    /// The objects differ. Holds the first object's value, which a number or int field starts a
    /// drag or a typed edit from.
    Mixed(Value),
    /// The objects hold 3D points or rotations that differ.
    MixedTriple {
        /// Each component shared by every object: millimetres for a 3D point, radians for a
        /// rotation. `None` where the objects differ.
        values: [Option<f64>; 3],
        /// The first object's value in the same unit, which a component that differs starts a
        /// drag or a typed edit from.
        first: DVec3,
    },
    /// There are no objects, or the value has not been set yet. A list field over it is an
    /// editable empty list.
    Missing,
}

impl FieldValue {
    /// The value of a parameter across `values`, one per object.
    ///
    /// An empty slice gives `Missing` and equal values give `Single`. 3D points or rotations that
    /// differ give `MixedTriple`, which keeps each component that every object shares and the
    /// first value. Any other difference gives `Mixed` holding the first value.
    pub fn from_values(values: &[&Value]) -> FieldValue {
        let Some(first) = values.first() else {
            return FieldValue::Missing;
        };
        if values.iter().all(|value| value == first) {
            return FieldValue::Single((*first).clone());
        }
        if let Some(triples) = triples(values) {
            let first = triples[0];
            return FieldValue::MixedTriple {
                values: std::array::from_fn(|axis| {
                    let shared = triples.iter().all(|triple| triple[axis] == first[axis]);
                    shared.then_some(first[axis])
                }),
                first,
            };
        }
        FieldValue::Mixed((*first).clone())
    }
}

/// The 3D points or the rotations in `values` as vectors, or `None` when they are not all of one of
/// those two types.
fn triples(values: &[&Value]) -> Option<Vec<DVec3>> {
    values
        .iter()
        .map(|value| match value {
            Value::Point3(vector) | Value::Rotation(vector) => Some(*vector),
            _ => None,
        })
        .collect()
}

/// What an editor reads besides the value.
#[derive(Clone, Copy, Debug)]
pub struct EditorEnv<'a> {
    /// The strings the editor shows.
    pub strings: &'a Strings,
    /// Whether the user may edit. A disabled editor still shows the value.
    pub enabled: bool,
}

/// A new value for a parameter, or for one coordinate of a point parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamEdit {
    /// Replace the whole value.
    Set(Value),
    /// Replace the x coordinate of a 3D point, in millimetres.
    PointX(f64),
    /// Replace the y coordinate of a 3D point, in millimetres.
    PointY(f64),
    /// Replace the z coordinate of a 3D point, in millimetres.
    PointZ(f64),
    /// Replace the x angle of a rotation, in radians.
    AngleX(f64),
    /// Replace the y angle of a rotation, in radians.
    AngleY(f64),
    /// Replace the z angle of a rotation, in radians.
    AngleZ(f64),
}

/// A change the user made in an editor.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamChange {
    /// The new value.
    pub edit: ParamEdit,
    /// The drag the change belongs to, so that the steps of one drag are one undo step. `None`
    /// for a change that is not part of a drag.
    pub gesture: Option<GestureId>,
}

/// Shows `help`, the help of a setting, as the hover text of `response`, which is its name or its
/// field, also while the field is disabled. An empty help shows nothing.
pub(crate) fn with_help(response: Response, help: &str) -> Response {
    if help.is_empty() {
        return response;
    }
    response.on_hover_text(help).on_disabled_hover_text(help)
}

/// Draws the editor for the parameter `def` and returns the change the user made this frame.
///
/// The editor is chosen by the parameter's type. It shows `value` in the display units, shows a
/// dash where objects differ, carries the parameter's label as its accessible name, and is
/// disabled when `env.enabled` is false.
pub fn param_field(
    ui: &mut Ui,
    def: &ParamDef,
    value: &FieldValue,
    env: &EditorEnv<'_>,
) -> Option<ParamChange> {
    show_field(ui, def, value, env).0
}

/// Whether the user can edit a parameter of type `ty`. The other types are shown read-only.
pub(crate) fn is_editable(ty: &ParamType) -> bool {
    match ty {
        ParamType::Ref { .. }
        | ParamType::RefList { .. }
        | ParamType::Mesh
        | ParamType::Items { .. }
        | ParamType::Spot
        | ParamType::Any => false,
        ParamType::List { item, .. } => is_editable(item),
        _ => true,
    }
}

/// Whether the fields of a 3D point or rotation parameter show the unit after their
/// numbers. A caller that states the unit once for the whole row hides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Suffix {
    /// Each number reads like `12.50 mm`.
    Shown,
    /// Each number reads like `12.50`. A typed unit suffix is still read.
    Hidden,
}

/// Draws the editor as [`param_field`] does and also returns its response, so that a caller can
/// attach a context menu or move the keyboard focus. A 3D point parameter's response covers
/// its three fields and has the id of the x field.
pub(crate) fn show_field(
    ui: &mut Ui,
    def: &ParamDef,
    value: &FieldValue,
    env: &EditorEnv<'_>,
) -> (Option<ParamChange>, Response) {
    show_field_with(ui, def, value, env, Suffix::Shown)
}

/// Draws the editor of the number parameter `def` as [`show_field`] does, for a number whose 0
/// means that it is not filled in: the field is empty at 0, and emptying it gives 0.
///
/// # Panics
///
/// When `def` is not a number parameter.
pub(crate) fn show_number_blank_at_zero(
    ui: &mut Ui,
    def: &ParamDef,
    value: &FieldValue,
    env: &EditorEnv<'_>,
    empty: &str,
) -> (Option<ParamChange>, Response) {
    let ParamType::Number { unit, min, max } = def.ty else {
        panic!("{} is a number", def.name);
    };
    let inner = ui.add_enabled_ui(env.enabled, |ui| {
        number_editor(ui, &def.label, unit, min..=max, value, Some(empty), env)
    });
    inner.inner
}

/// Draws the editor of the choice `def` with each choice that `closed` gives a reason for greyed,
/// the reason as its hover text.
pub(crate) fn show_choice_closed(
    ui: &mut Ui,
    def: &ParamDef,
    value: &FieldValue,
    env: &EditorEnv<'_>,
    closed: &dyn Fn(&str) -> Option<String>,
) -> (Option<ParamChange>, Response) {
    let ParamType::Choice { options } = &def.ty else {
        panic!("{} is a choice", def.name);
    };
    let inner = ui.add_enabled_ui(env.enabled, |ui| {
        choice_editor(ui, options, &def.label, value, env, closed)
    });
    inner.inner
}

/// Draws the editor as [`show_field`] does, with the unit of a 3D point or rotation shown
/// or hidden by `suffix`. A parameter of any other type ignores `suffix`.
pub(crate) fn show_field_with(
    ui: &mut Ui,
    def: &ParamDef,
    value: &FieldValue,
    env: &EditorEnv<'_>,
    suffix: Suffix,
) -> (Option<ParamChange>, Response) {
    show_field_axes(ui, def, value, env, suffix, [true; 3])
}

/// Draws the editor as [`show_field_with`] does, with the fields of a 3D point or rotation that
/// `open` leaves out disabled. A parameter of any other type ignores `open`.
pub(crate) fn show_field_axes(
    ui: &mut Ui,
    def: &ParamDef,
    value: &FieldValue,
    env: &EditorEnv<'_>,
    suffix: Suffix,
    open: [bool; 3],
) -> (Option<ParamChange>, Response) {
    let name = def.label.as_str();
    let inner = ui.add_enabled_ui(env.enabled, |ui| match &def.ty {
        ParamType::Number { unit, min, max } => {
            number_editor(ui, name, *unit, *min..=*max, value, None, env)
        }
        ParamType::Int { min, max } => int_editor(ui, name, *min..=*max, value, env),
        ParamType::Point3 => {
            let help = &def.help;
            point3_editor(ui, name, value, env, Fields { suffix, open, help })
        }
        ParamType::Rotation => {
            let help = &def.help;
            rotation_editor(ui, name, value, env, Fields { suffix, open, help })
        }
        ParamType::Bool => bool_editor(ui, name, value),
        ParamType::Text { .. } if def.name.as_str() == "colour" => {
            colour_editor(ui, name, value, env)
        }
        ParamType::Text {
            multiline,
            max_chars,
        } => {
            let original = match value {
                FieldValue::Single(Value::Text(text)) => text.as_str(),
                _ => "",
            };
            let mixed = !matches!(value, FieldValue::Single(Value::Text(_)));
            let (text, response) =
                text_editor(ui, original, mixed, *multiline, Some(*max_chars), env);
            let change = text.map(|text| set(Value::Text(text)));
            (change, response.accessible_name(name))
        }
        ParamType::Choice { options } => choice_editor(ui, options, name, value, env, &|_| None),
        ParamType::FilePath { .. } => {
            let path = match value {
                FieldValue::Single(Value::Path(path)) => Some(path.display().to_string()),
                _ => None,
            };
            let (text, response) = text_editor(
                ui,
                path.as_deref().unwrap_or(""),
                path.is_none(),
                false,
                None,
                env,
            );
            let change = text.map(|text| set(Value::Path(PathBuf::from(text))));
            (change, response.accessible_name(name))
        }
        ParamType::List { item, .. } if is_editable(item) => match value {
            FieldValue::Single(Value::List(items)) => list_editor(ui, def, item, name, items, env),
            FieldValue::Missing => list_editor(ui, def, item, name, &[], env),
            _ => (None, read_only(ui, name, &def.ty, value, env)),
        },
        ParamType::List { .. }
        | ParamType::Ref { .. }
        | ParamType::RefList { .. }
        | ParamType::Mesh
        | ParamType::Items { .. }
        | ParamType::Spot
        | ParamType::Any => (None, read_only(ui, name, &def.ty, value, env)),
    });
    inner.inner
}

/// The text of one list item as the list field shows it: a number in its display unit without
/// the unit suffix, a 3D point or a rotation as three such numbers separated by spaces, a boolean
/// as `true` or `false`, and a choice as its option id. Numbers use the shortest text that reads
/// back as the same display value.
fn list_item_text(item: &Value) -> String {
    match item {
        Value::Bool(flag) => flag.to_string(),
        Value::Int(int) => int.to_string(),
        Value::Number { value, unit } => to_display(*unit, *value).to_string(),
        Value::Choice(id) => id.clone(),
        Value::Path(path) => path.display().to_string(),
        Value::Point3(point) => triple_text(*point, Unit::Millimetre),
        Value::Rotation(angles) => triple_text(*angles, Unit::Radian),
        Value::Text(_)
        | Value::Ref(_)
        | Value::RefList(_)
        | Value::Mesh(_)
        | Value::List(_)
        | Value::Items(_)
        | Value::Spot { .. } => {
            unreachable!("a list parameter holds no item of this type")
        }
    }
}

/// Three numbers of unit `unit` in their display unit, separated by spaces.
fn triple_text(vector: DVec3, unit: Unit) -> String {
    let [x, y, z] = vector.to_array().map(|value| to_display(unit, value));
    format!("{x} {y} {z}")
}

/// The three numbers typed in `text`, separated by whitespace, converted from the display unit
/// to `unit`, or `None` when the text is not exactly three numbers.
fn parse_triple(text: &str, unit: Unit) -> Option<DVec3> {
    let mut numbers = text.split_whitespace();
    let (x, y, z) = (numbers.next()?, numbers.next()?, numbers.next()?);
    if numbers.next().is_some() {
        return None;
    }
    let [x, y, z] = [x, y, z].map(|number| number.parse().ok());
    Some(DVec3::new(
        from_display(unit, x?),
        from_display(unit, y?),
        from_display(unit, z?),
    ))
}

/// The text of a list: its items in the form of `list_item_text`, separated by `; `.
fn list_text(items: &[Value]) -> String {
    let texts: Vec<String> = items.iter().map(list_item_text).collect();
    texts.join("; ")
}

/// The value of one list item typed as `text`, or `None` when the text is not of the item type
/// `ty`. A number is read in the display unit and stored in the stored unit.
fn parse_list_item(text: &str, ty: &ParamType) -> Option<Value> {
    match ty {
        ParamType::Bool => match text {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        ParamType::Int { .. } => text.parse().ok().map(Value::Int),
        ParamType::Number { unit, .. } => {
            let value = text.parse().ok()?;
            Some(Value::Number {
                value: from_display(*unit, value),
                unit: *unit,
            })
        }
        ParamType::Choice { .. } => Some(Value::Choice(text.to_owned())),
        ParamType::FilePath { .. } => (!text.is_empty()).then(|| Value::Path(text.into())),
        ParamType::Point3 => parse_triple(text, Unit::Millimetre).map(Value::Point3),
        ParamType::Rotation => parse_triple(text, Unit::Radian).map(Value::Rotation),
        _ => None,
    }
}

/// The list a user typed: items separated by `;`, each of the item type `ty`. Empty or blank text
/// is the empty list. Returns `None` when any item is empty or does not parse.
fn parse_list(text: &str, ty: &ParamType) -> Option<Value> {
    if text.trim().is_empty() {
        return Some(Value::List(Vec::new()));
    }
    let items: Option<Vec<Value>> = text
        .split(';')
        .map(|part| parse_list_item(part.trim(), ty))
        .collect();
    items.map(Value::List)
}

/// The editor of a list parameter whose objects all hold the list `items`: a single-line text field
/// of items separated by semicolons.
///
/// The text lives in temporary memory while the field has the focus, and stays there while it does
/// not parse or fails the parameter's own check, so the field keeps showing it in the error
/// colour. The field returns a list when the focus moves away from text that differs from the
/// shown list and passes the check.
fn list_editor(
    ui: &mut Ui,
    def: &ParamDef,
    item: &ParamType,
    name: &str,
    items: &[Value],
    env: &EditorEnv<'_>,
) -> (Option<ParamChange>, Response) {
    let original = list_text(items);
    let valid = |text: &str| parse_list(text, item).filter(|list| def.check(list).is_ok());
    let id = ui.next_auto_id();
    let mut text = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| original.clone());
    let invalid = text != original && valid(&text).is_none();
    let mut edit = TextEdit::singleline(&mut text).id(id);
    if invalid {
        edit = edit.text_color(ui.visuals().error_fg_color);
    }
    let response = ui
        .add(edit)
        .on_hover_text(env.strings.text(Text::FieldListHint))
        .accessible_name(name);
    if holds_focus(&response) {
        ui.data_mut(|data| data.insert_temp(id, text));
        return (None, response);
    }
    if text == original {
        ui.data_mut(|data| data.remove_temp::<String>(id));
        return (None, response);
    }
    match valid(&text) {
        Some(list) => {
            ui.data_mut(|data| data.remove_temp::<String>(id));
            (response.lost_focus().then(|| set(list)), response)
        }
        None => {
            ui.data_mut(|data| data.insert_temp(id, text));
            (None, response)
        }
    }
}

/// A change that replaces the whole value, outside any drag.
fn set(value: Value) -> ParamChange {
    ParamChange {
        edit: ParamEdit::Set(value),
        gesture: None,
    }
}

/// The text of a number in its display unit, or the mixed-value dash for `None`.
///
/// `value` is in the stored unit `unit`.
pub(crate) fn number_text(value: Option<f64>, unit: Unit, strings: &Strings) -> String {
    match value {
        Some(value) => display_number(unit, value),
        None => strings.text(Text::FieldMixed).to_owned(),
    }
}

/// The parameters every object has: the first object's kind parameters, in schema order, that
/// the kind of every other object also has under the same name with an equal type.
pub(crate) fn common_params<'a>(objects: &[&Object], catalog: &'a Catalog) -> Vec<&'a ParamDef> {
    let Some(first) = objects.first() else {
        return Vec::new();
    };
    let Some(schema) = catalog.kind(first.kind()) else {
        return Vec::new();
    };
    let shared = |def: &&ParamDef| {
        objects[1..].iter().all(|object| {
            let other = catalog
                .kind(object.kind())
                .and_then(|kind| kind.params.get(&def.name));
            other.is_some_and(|other| other.ty == def.ty)
        })
    };
    schema.params.defs().iter().filter(shared).collect()
}

/// The temporary-memory slot of the gestures of drags that were cut short.
const CANCELLED_GESTURES: &str = "vulcan_cancelled_gestures";

/// The gestures of the drags of number fields that were cut short since the last call, oldest
/// first, and forgets them. A panel that applies the changes of its fields takes the steps of each
/// back with `PanelContext::cancel_gesture`.
pub(crate) fn take_cancelled_gestures(ctx: &egui::Context) -> Vec<GestureId> {
    ctx.data_mut(|data| {
        std::mem::take(
            data.get_temp_mut_or_default::<Vec<GestureId>>(Id::unique(CANCELLED_GESTURES)),
        )
    })
}

/// Takes back a drag of a number field whose value is no part of the project, such as the width
/// of a brush. Call it after the field, with a `field` of its own, the value the field showed and
/// the gesture of its change in this frame. Gives the value from before the drag in the frame in
/// which Escape cuts that drag short.
pub(crate) fn taken_back<T: Clone + Send + Sync + 'static>(
    ctx: &egui::Context,
    field: Id,
    shown: T,
    gesture: Option<GestureId>,
) -> Option<T> {
    if let Some(gesture) = gesture {
        ctx.data_mut(|data| {
            let held = data.get_temp::<(GestureId, T)>(field);
            if held.is_none_or(|(known, _)| known != gesture) {
                data.insert_temp(field, (gesture, shown));
            }
        });
    }
    let cancelled = take_cancelled_gestures(ctx);
    let (gesture, before) = ctx.data(|data| data.get_temp::<(GestureId, T)>(field))?;
    cancelled.contains(&gesture).then_some(before)
}

/// What a drag field reports after a frame: the new value in the stored unit and the drag it
/// belongs to.
struct NumberChange {
    /// The new value, in the stored unit.
    value: f64,
    /// The drag the change belongs to, if any.
    gesture: Option<GestureId>,
}

/// The gesture of the drag that `response` is part of, for this frame.
///
/// A fresh id is stored in temporary memory under the field's id when a drag starts. It is
/// returned only while the field is being dragged (including the frame the drag stops) and is
/// removed on the first frame after that, so every change of one drag carries the same id and a
/// typed change carries none, even when a drag ended without the field seeing its stop.
///
/// While the field is typed in or dragged it claims Escape. A drag that the toolkit stops with an
/// Escape press in the same frame is cut short: its gesture is kept for `take_cancelled_gestures`,
/// so the panel that applies the changes can take the steps of the drag back.
fn track_gesture(ui: &Ui, response: &Response) -> Option<GestureId> {
    if response.drag_started() {
        ui.data_mut(|data| data.insert_temp(response.id, GestureId::fresh()));
    }
    let gesture = (response.dragged() || response.drag_stopped())
        .then(|| ui.data(|data| data.get_temp::<GestureId>(response.id)))
        .flatten();
    if response.dragged() || holds_focus(response) {
        claim_escape(ui.ctx());
    }
    if response.drag_stopped()
        && ui.input(|input| input.key_pressed(Key::Escape))
        && let Some(gesture) = gesture
    {
        ui.data_mut(|data| {
            data.get_temp_mut_or_default::<Vec<GestureId>>(Id::unique(CANCELLED_GESTURES))
                .push(gesture);
        });
    }
    if !response.dragged() {
        ui.data_mut(|data| data.remove::<GestureId>(response.id));
    }
    gesture
}

/// The number a typed text means: the text without the unit suffix, evaluated as arithmetic in the
/// display unit.
fn parse_display(text: &str, suffix: &str) -> Option<f64> {
    let text = text.trim();
    evaluate(text.strip_suffix(suffix).unwrap_or(text)).ok()
}

/// The number a typed text means in a whole-number field, or `None` when the arithmetic does not
/// give a whole number.
fn parse_whole(text: &str) -> Option<f64> {
    evaluate_whole(text).ok().map(|whole| whole as f64)
}

/// Chooses all the text of the number box of `response` when it is clicked, so that typing
/// replaces the number, also in a box that already has the keyboard focus.
fn choose_all_on_click(ui: &Ui, response: &Response) {
    if response.clicked() && holds_focus(response) {
        let mut state = TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
        // The text field shortens the range to the text it holds.
        let all = CCursorRange::two(CCursor::new(0), CCursor::new(usize::MAX));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), response.id);
    }
}

/// Runs `parse` on `text` and records `text` in `refused` when it gives `None`, except for
/// an emptied box, which keeps its value, and for the mixed-value dash, which the field shows in
/// place of a number and which is not typed text.
fn parse_recording(
    text: &str,
    parse: &dyn Fn(&str) -> Option<f64>,
    refused: &RefCell<Option<String>>,
    mixed_text: Option<&str>,
) -> Option<f64> {
    let parsed = parse(text);
    if parsed.is_none() && !text.trim().is_empty() && mixed_text != Some(text.trim()) {
        *refused.borrow_mut() = Some(text.to_owned());
    }
    parsed
}

/// Keeps the text a drag field's parser refused under the field's `id`, so that
/// `refused_field` shows it from the next frame on.
fn remember_refusal(ui: &Ui, id: Id, refused: &RefCell<Option<String>>) {
    if let Some(text) = refused.take() {
        ui.data_mut(|data| data.insert_temp(id, text));
    }
}

/// Whether the widget of `response` has the keyboard focus inside the program. `has_focus` also
/// asks whether the program's window is in front, so by it a text half typed would be dropped
/// when the person looks something up in another program.
pub(crate) fn holds_focus(response: &Response) -> bool {
    let id = response.id;
    response.ctx.memory(|memory| memory.has_focus(id))
}

/// The refused text of the drag field `id`, if it has any.
fn refused_text(ui: &Ui, id: Id) -> Option<String> {
    ui.data(|data| data.get_temp::<String>(id))
}

/// A single-line text field holding `text`, which the parser of the drag field `id` refused, in
/// the error colour. It stands in for the drag field while the text stays refused.
///
/// Enter or a loss of focus reads the text with `parse`: a number ends the refusal and is
/// returned, and text that is refused again stays. Escape drops the text, so that the drag field
/// shows its value again. The text lives in temporary memory under `id`. The field has an id of its
/// own, so that the drag field never sees the focus that this field gives up.
fn refused_field(
    ui: &mut Ui,
    id: Id,
    mut text: String,
    parse: &dyn Fn(&str) -> Option<f64>,
) -> (Option<f64>, Response) {
    let edit = TextEdit::singleline(&mut text)
        .id(id.with("refused"))
        .text_color(ui.visuals().error_fg_color)
        .desired_width(0.0)
        .min_size(ui.spacing().interact_size);
    let response = ui.add(edit);
    choose_all_on_click(ui, &response);
    if holds_focus(&response) {
        claim_escape(ui.ctx());
    }
    let escaped = ui.input(|input| input.key_pressed(Key::Escape));
    if escaped && (holds_focus(&response) || response.lost_focus()) {
        ui.data_mut(|data| data.remove_temp::<String>(id));
        return (None, response);
    }
    if response.lost_focus() {
        let number = parse(&text);
        // An emptied box gives its old value back.
        if number.is_some() || text.trim().is_empty() {
            ui.data_mut(|data| data.remove_temp::<String>(id));
            return (number, response);
        }
    }
    ui.data_mut(|data| data.insert_temp(id, text));
    (None, response)
}

/// How a drag field drags and reads.
#[derive(Clone, Copy)]
struct Look<'a> {
    /// The drag speed in the stored unit per pixel.
    speed: f64,
    /// Whether the text shows the unit.
    suffix: Suffix,
    /// The text an empty field shows for 0, where an empty field reads as 0.
    blank_at_zero: Option<&'a str>,
    /// Whether the field is disabled although the editor around it is not.
    closed: bool,
}

/// A drag field over a number of the stored unit `unit`.
///
/// `shown` is the stored value the field starts a drag or a typed edit from. A `mixed` field shows
/// the mixed-value dash instead and reports every change. `bounds` and `look.speed` are in the stored
/// unit; the field converts them to the display unit. The field never rewrites a value outside
/// its bounds, and commits typed text only on Enter or when it loses focus. The text is
/// arithmetic in the display unit; text that does not evaluate writes nothing and stays in the
/// field in the error colour until it evaluates or Escape drops it.
fn drag_number(
    ui: &mut Ui,
    unit: Unit,
    shown: f64,
    mixed: bool,
    bounds: RangeInclusive<f64>,
    look: Look<'_>,
    env: &EditorEnv<'_>,
) -> (Option<NumberChange>, Response) {
    let range = to_display(unit, *bounds.start())..=to_display(unit, *bounds.end());
    // A mixed field starts from the first object's value, kept inside the bounds.
    let start = if mixed {
        shown.clamp(*bounds.start(), *bounds.end())
    } else {
        shown
    };
    let old = to_display(unit, start);
    let mut display = old;
    let typed_suffix = suffix(unit);
    // A number that must be positive refuses zero and less, which clamping would turn into the
    // smallest value.
    let parse = |text: &str| {
        if look
            .blank_at_zero
            .is_some_and(|empty| text.trim().is_empty() || text.trim() == empty)
        {
            return Some(0.0);
        }
        parse_display(text, typed_suffix).filter(|&typed| *bounds.start() <= 0.0 || typed > 0.0)
    };
    let id = ui.next_auto_id();
    if let Some(text) = refused_text(ui, id) {
        let (typed, response) = refused_field(ui, id, text, &parse);
        let change = typed.and_then(|typed| {
            let typed = typed.clamp(*range.start(), *range.end());
            (mixed || typed != rounded(old)).then(|| NumberChange {
                value: from_display(unit, typed).clamp(*bounds.start(), *bounds.end()),
                gesture: None,
            })
        });
        return (change, response);
    }
    let refused = RefCell::new(None);
    let mixed_text = mixed.then(|| env.strings.text(Text::FieldMixed));
    let field = DragValue::new(&mut display)
        .range(range)
        .speed(to_display(unit, look.speed))
        .clamp_existing_to_range(false)
        .update_while_editing(false)
        .custom_formatter(|number, _| {
            let number = rounded(number);
            if let Some(empty) = look.blank_at_zero
                && !mixed
                && number == 0.0
            {
                return empty.to_owned();
            }
            match (mixed, look.suffix) {
                (false, Suffix::Hidden) => units::number(number),
                _ => {
                    let stored = (!mixed).then(|| from_display(unit, number));
                    number_text(stored, unit, env.strings)
                }
            }
        })
        .custom_parser(|text| parse_recording(text, &parse, &refused, mixed_text));
    let response = ui.add_enabled(!look.closed, field);
    choose_all_on_click(ui, &response);
    remember_refusal(ui, id, &refused);
    let differs = display != rounded(old);
    let gesture = track_gesture(ui, &response);
    let change = (response.changed() && (mixed || differs)).then(|| NumberChange {
        // The round trip through the display unit can land one step above a bound; the clamp
        // keeps the stored value inside the bounds the command checks.
        value: from_display(unit, display).clamp(*bounds.start(), *bounds.end()),
        gesture,
    });
    (change, response)
}

/// The drag speed of a number of `unit` in that unit, per pixel: 0.1 mm, 0.5 degree, 1% for a
/// factor, 0.05 s, 0.1 mm/s, 1 °C, 0.01 g/ml or 0.1 of a price.
fn number_speed(unit: Unit) -> f64 {
    match unit {
        Unit::Millimetre => 0.1,
        Unit::Radian => 0.5_f64.to_radians(),
        Unit::Dimensionless => 0.01,
        Unit::Second => 0.05,
        Unit::MillimetrePerSecond => 0.1,
        Unit::Celsius => 1.0,
        Unit::GramPerMillilitre => 0.01,
        Unit::Newton | Unit::SquareMillimetre | Unit::MoneyPerLitre => 0.1,
    }
}

/// The editor of a number parameter.
fn number_editor(
    ui: &mut Ui,
    name: &str,
    unit: Unit,
    bounds: RangeInclusive<f64>,
    value: &FieldValue,
    blank_at_zero: Option<&str>,
    env: &EditorEnv<'_>,
) -> (Option<ParamChange>, Response) {
    let (shown, mixed) = match value {
        FieldValue::Single(Value::Number { value, .. }) => (*value, false),
        FieldValue::Mixed(Value::Number { value, .. }) => (*value, true),
        _ => (0.0, true),
    };
    let look = Look {
        speed: number_speed(unit),
        suffix: Suffix::Shown,
        blank_at_zero,
        closed: false,
    };
    let (change, response) = drag_number(ui, unit, shown, mixed, bounds, look, env);
    let change = change.map(|change| ParamChange {
        edit: ParamEdit::Set(Value::Number {
            value: change.value,
            unit,
        }),
        gesture: change.gesture,
    });
    (change, response.accessible_name(name))
}

/// The editor of a whole-number parameter: a drag field of 0.25 per pixel with no suffix.
fn int_editor(
    ui: &mut Ui,
    name: &str,
    bounds: RangeInclusive<i64>,
    value: &FieldValue,
    env: &EditorEnv<'_>,
) -> (Option<ParamChange>, Response) {
    let (shown, mixed) = match value {
        FieldValue::Single(Value::Int(int)) => (*int, false),
        FieldValue::Mixed(Value::Int(int)) => (*int, true),
        _ => (0, true),
    };
    // A mixed field starts from the first object's value, kept inside the bounds.
    let old = if mixed {
        shown.clamp(*bounds.start(), *bounds.end())
    } else {
        shown
    };
    let id = ui.next_auto_id();
    if let Some(text) = refused_text(ui, id) {
        let (typed, response) = refused_field(ui, id, text, &parse_whole);
        let change = typed.and_then(|typed| {
            let typed = (typed as i64).clamp(*bounds.start(), *bounds.end());
            (mixed || typed != old).then(|| set(Value::Int(typed)))
        });
        return (change, response.accessible_name(name));
    }
    let refused = RefCell::new(None);
    let mut number = old;
    let mixed_text = env.strings.text(Text::FieldMixed);
    let mut field = DragValue::new(&mut number)
        .range(bounds.clone())
        .speed(0.25)
        .clamp_existing_to_range(false)
        .update_while_editing(false)
        .custom_parser(|text| {
            parse_recording(text, &parse_whole, &refused, mixed.then_some(mixed_text))
        });
    if mixed {
        field = field.custom_formatter(|_, _| mixed_text.to_owned());
    }
    let response = ui.add(field);
    choose_all_on_click(ui, &response);
    remember_refusal(ui, id, &refused);
    let gesture = track_gesture(ui, &response);
    let change = (response.changed() && (mixed || number != old)).then_some(ParamChange {
        edit: ParamEdit::Set(Value::Int(number)),
        gesture,
    });
    (change, response.accessible_name(name))
}

/// Runs `add_contents` in a row that wraps onto further lines at the right edge of `ui`, and
/// returns what it returns.
///
/// The row sits in a vertical layout of its own. A grid cell holds a wrapping row at the height
/// of one line, centred in the cell, so the lines after the first would run past the end of the
/// cell and over the next row; a vertical layout starts at the top of the cell and its height is
/// that of every line.
///
/// In a sizing pass, the invisible first frame of a grid, the cell is only as wide as the
/// smallest cell. The row stays on one line there: wrapped to that width it would record a
/// height that the next frames have to shrink again.
fn wrapped_row<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    if ui.is_sizing_pass() {
        return ui.horizontal(add_contents).inner;
    }
    ui.vertical(|ui| ui.horizontal_wrapped(add_contents).inner)
        .inner
}

/// The space inside each side of an axis field that shows a bare number, in points.
const AXIS_FIELD_PADDING: f32 = 3.0;

/// The gap between two axis fields that show bare numbers, in points.
const AXIS_FIELD_GAP: f32 = 4.0;

/// A wrapped row of the fields of a point or a rotation. Fields that show bare numbers sit closer
/// together and hold less space than other fields, so that three of them with three digits before
/// the decimal point fit beside the widest label of the property panel at its default width.
fn axis_row<R>(ui: &mut Ui, suffix: Suffix, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    wrapped_row(ui, |ui| {
        if suffix == Suffix::Hidden {
            let spacing = ui.spacing_mut();
            spacing.button_padding.x = AXIS_FIELD_PADDING;
            spacing.item_spacing.x = AXIS_FIELD_GAP;
        }
        add_contents(ui)
    })
}

/// Whether the editor of a parameter of type `ty` names each of its fields by an axis, so that a
/// row label cannot name the editor as a whole.
pub(crate) fn names_its_axes(ty: &ParamType) -> bool {
    matches!(ty, ParamType::Point3 | ParamType::Rotation)
}

/// One field of a three-component editor: the text of its accessible name and the edit it reports.
type Axis = (Text, fn(f64) -> ParamEdit);

/// How the three fields of a point or a rotation show.
#[derive(Clone, Copy)]
struct Fields<'a> {
    suffix: Suffix,
    /// Which of the three fields can be edited.
    open: [bool; 3],
    /// The hover text of each field; empty for none.
    help: &'a str,
}

/// The editor of a parameter of three components of the stored unit `unit`: one drag field for
/// each, unbounded, in one wrapped row. A field is named by its `axes` text with the parameter
/// name `name`. The returned response covers all three fields.
fn triple_editor(
    ui: &mut Ui,
    name: &str,
    unit: Unit,
    value: &FieldValue,
    axes: [Axis; 3],
    env: &EditorEnv<'_>,
    fields: Fields,
) -> (Option<ParamChange>, Response) {
    let Fields { suffix, open, help } = fields;
    let parts: [(f64, bool); 3] = match value {
        FieldValue::Single(Value::Point3(vector) | Value::Rotation(vector)) => {
            vector.to_array().map(|component| (component, false))
        }
        FieldValue::MixedTriple { values, first } => std::array::from_fn(|axis| {
            (values[axis].unwrap_or(first[axis]), values[axis].is_none())
        }),
        _ => [(0.0, true); 3],
    };
    let unbounded = f64::NEG_INFINITY..=f64::INFINITY;
    let look = Look {
        speed: number_speed(unit),
        suffix,
        blank_at_zero: None,
        closed: false,
    };
    axis_row(ui, suffix, |ui| {
        let mut change = None;
        let mut responses = Vec::with_capacity(3);
        for (((shown, mixed), (text, edit)), open) in parts.into_iter().zip(axes).zip(open) {
            let look = Look {
                closed: !open,
                ..look
            };
            let (axis_change, response) =
                drag_number(ui, unit, shown, mixed, unbounded.clone(), look, env);
            let axis_name = env.strings.format(text, &[("param", name)]);
            responses.push(with_help(response.accessible_name(axis_name), help));
            change = change.or_else(|| {
                axis_change.map(|axis_change| ParamChange {
                    edit: edit(axis_change.value),
                    gesture: axis_change.gesture,
                })
            });
        }
        let response = responses
            .into_iter()
            .reduce(|all, response| all.union(response))
            .expect("a three-component editor has three fields");
        (change, response)
    })
}

/// The editor of a 3D point parameter: x, y and z drag fields in display length units.
fn point3_editor(
    ui: &mut Ui,
    name: &str,
    value: &FieldValue,
    env: &EditorEnv<'_>,
    fields: Fields,
) -> (Option<ParamChange>, Response) {
    let axes: [Axis; 3] = [
        (Text::FieldPointX, ParamEdit::PointX),
        (Text::FieldPointY, ParamEdit::PointY),
        (Text::FieldPointZ, ParamEdit::PointZ),
    ];
    triple_editor(ui, name, Unit::Millimetre, value, axes, env, fields)
}

/// The editor of a rotation parameter: x, y and z drag fields in display angle units, with the
/// angles stored in radians.
fn rotation_editor(
    ui: &mut Ui,
    name: &str,
    value: &FieldValue,
    env: &EditorEnv<'_>,
    fields: Fields,
) -> (Option<ParamChange>, Response) {
    let axes: [Axis; 3] = [
        (Text::FieldAngleX, ParamEdit::AngleX),
        (Text::FieldAngleY, ParamEdit::AngleY),
        (Text::FieldAngleZ, ParamEdit::AngleZ),
    ];
    triple_editor(ui, name, Unit::Radian, value, axes, env, fields)
}

/// The editor of a boolean parameter: a checkbox with no text of its own, indeterminate when
/// the objects differ.
fn bool_editor(ui: &mut Ui, name: &str, value: &FieldValue) -> (Option<ParamChange>, Response) {
    let (mut checked, mixed) = match value {
        FieldValue::Single(Value::Bool(checked)) => (*checked, false),
        _ => (false, true),
    };
    let response = ui.add(Checkbox::without_text(&mut checked).indeterminate(mixed));
    let change = response
        .changed()
        .then(|| set(Value::Bool(mixed || checked)));
    (change, response.accessible_name(name))
}

/// The editor of a colour kept as `#rrggbb` text, empty for none: a swatch that opens a colour
/// picker, followed by the colour's text, or "Automatic" when none is set. The changes of one
/// drag in the picker share a gesture.
fn colour_editor(
    ui: &mut Ui,
    name: &str,
    value: &FieldValue,
    env: &EditorEnv<'_>,
) -> (Option<ParamChange>, Response) {
    let text = match value {
        FieldValue::Single(Value::Text(text)) => Some(text.as_str()),
        _ => None,
    };
    let current = text.and_then(|text| Color32::from_hex(text).ok());
    let mut colour = current.unwrap_or_else(|| theme::colour(ui.ctx(), Role::WeakText));
    ui.horizontal(|ui| {
        let response = color_edit_button_srgba(ui, &mut colour, Alpha::Opaque);
        let word = match text {
            None => env.strings.text(Text::FieldMixed),
            Some("") => env.strings.text(Text::FieldAutomatic),
            Some(text) => text,
        };
        ui.weak(word);
        let id = response.id.with("gesture");
        let change = response.changed().then(|| {
            let held = ui.data(|data| data.get_temp::<GestureId>(id));
            let gesture = held.unwrap_or_else(GestureId::fresh);
            ui.data_mut(|data| data.insert_temp(id, gesture));
            let text = format!("#{:02x}{:02x}{:02x}", colour.r(), colour.g(), colour.b());
            ParamChange {
                edit: ParamEdit::Set(Value::Text(text)),
                gesture: Some(gesture),
            }
        });
        if !ui.input(|input| input.pointer.any_down()) {
            ui.data_mut(|data| data.remove::<GestureId>(id));
        }
        (change, response.accessible_name(name))
    })
    .inner
}

/// A colour picker over a colour kept as `#rrggbb` text, with the choice of no own colour, the
/// empty text.
pub(crate) fn colour_picker(
    ui: &mut Ui,
    name: &str,
    value: &FieldValue,
    env: &EditorEnv<'_>,
) -> (Option<ParamChange>, Response) {
    let text = match value {
        FieldValue::Single(Value::Text(text)) => text.as_str(),
        _ => "",
    };
    let none = theme::colour(ui.ctx(), Role::WeakText);
    let mut colour = Color32::from_hex(text).unwrap_or(none);
    ui.vertical(|ui| {
        let automatic = env.strings.text(Text::FieldAutomatic);
        let none = ui.radio(text.is_empty(), automatic);
        let picked = color_picker_color32(ui, &mut colour, Alpha::Opaque);
        let text = if picked {
            Some(format!(
                "#{:02x}{:02x}{:02x}",
                colour.r(),
                colour.g(),
                colour.b()
            ))
        } else {
            none.clicked().then(String::new)
        };
        let change = text.map(|text| ParamChange {
            edit: ParamEdit::Set(Value::Text(text)),
            gesture: None,
        });
        (change, none.accessible_name(name))
    })
    .inner
}

/// A text field over `original`, limited to `limit` characters.
///
/// While the field has the keyboard focus its text lives in temporary memory. The field returns
/// the text when Enter ends a single-line edit or the focus moves away, and only when it differs
/// from `original`. A `mixed` field shows the mixed-value dash as hint text over empty text.
fn text_editor(
    ui: &mut Ui,
    original: &str,
    mixed: bool,
    multiline: bool,
    limit: Option<usize>,
    env: &EditorEnv<'_>,
) -> (Option<String>, Response) {
    let id = ui.next_auto_id();
    let mut text = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| original.to_owned());
    let mut edit = if multiline {
        TextEdit::multiline(&mut text)
    } else {
        TextEdit::singleline(&mut text)
    };
    edit = edit.id(id);
    if let Some(limit) = limit {
        edit = edit.char_limit(limit);
    }
    if mixed {
        edit = edit.hint_text(env.strings.text(Text::FieldMixed));
    }
    let response = ui.add(edit);
    if holds_focus(&response) {
        ui.data_mut(|data| data.insert_temp(id, text));
        return (None, response);
    }
    ui.data_mut(|data| data.remove_temp::<String>(id));
    let committed = (response.lost_focus() && text != original).then_some(text);
    (committed, response)
}

/// The editor of a choice parameter: a combo box of the option labels.
fn choice_editor(
    ui: &mut Ui,
    options: &[ChoiceOption],
    name: &str,
    value: &FieldValue,
    env: &EditorEnv<'_>,
    closed: &dyn Fn(&str) -> Option<String>,
) -> (Option<ParamChange>, Response) {
    let current = match value {
        FieldValue::Single(Value::Choice(id)) => Some(id.as_str()),
        _ => None,
    };
    let shown = options
        .iter()
        .find(|option| Some(option.id.as_str()) == current)
        .map_or_else(
            || env.strings.text(Text::FieldMixed).to_owned(),
            |option| option.label.clone(),
        );
    let mut chosen = None;
    let combo = ComboBox::from_id_salt(ui.next_auto_id())
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for option in options {
                let selected = Some(option.id.as_str()) == current;
                let why = closed(&option.id);
                let entry = egui::Button::selectable(selected, &option.label);
                let mut response = ui.add_enabled(why.is_none(), entry);
                if let Some(why) = why {
                    response = response.on_disabled_hover_text(why);
                }
                if response.clicked() && !selected {
                    chosen = Some(option.id.clone());
                }
            }
        });
    let change = chosen.map(|id| set(Value::Choice(id)));
    (change, combo.response.accessible_name(name))
}

/// Draws a value of the type `ty` that the user cannot edit, greyed out, and returns its
/// response. The accessibility node is named `name`; a label node keeps the shown text as its
/// value.
fn read_only(
    ui: &mut Ui,
    name: &str,
    ty: &ParamType,
    value: &FieldValue,
    env: &EditorEnv<'_>,
) -> Response {
    let strings = env.strings;
    let text = match (ty, value) {
        (ParamType::Ref { .. }, FieldValue::Single(Value::Ref(Some(id)))) => format!("#{id}"),
        (ParamType::Ref { .. }, FieldValue::Single(Value::Ref(None))) => {
            strings.text(Text::FieldNone).to_owned()
        }
        (ParamType::RefList { .. }, FieldValue::Single(Value::RefList(ids))) => {
            strings.format(Text::FieldItems, &[("count", &ids.len().to_string())])
        }
        (ParamType::List { .. }, FieldValue::Single(Value::List(items))) => {
            strings.format(Text::FieldItems, &[("count", &items.len().to_string())])
        }
        (ParamType::Items { .. }, FieldValue::Single(Value::Items(items))) => {
            strings.format(Text::FieldItems, &[("count", &items.len().to_string())])
        }
        (ParamType::Spot, FieldValue::Single(Value::Spot { at, .. })) => {
            format!("{:.1}, {:.1}, {:.1} mm", at.x, at.y, at.z)
        }
        (ParamType::Mesh, FieldValue::Single(Value::Mesh(_))) => {
            strings.text(Text::FieldMesh).to_owned()
        }
        _ => strings.text(Text::FieldMixed).to_owned(),
    };
    ui.add_enabled(false, egui::Label::new(text))
        .accessible_name(name)
}
