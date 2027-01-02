// SPDX-License-Identifier: GPL-3.0-only
//! The settings panel: the settings of the selected step, else of the selected objects.
//!
//! A setting that differs from its default is bold, with the default beside it and an arrow
//! that reverts to it. Every change runs a command.

use vulcan_cmd::CommandId;
use vulcan_cmd::objects::{PlaceTarget, place_target};
use vulcan_cmd::plate::{
    changes, left_out, machine, no_place_for, picked_resin, second_light_uses, shown as shown_for,
    written,
};
use vulcan_cmd::slice::SliceInfo;
use vulcan_graph::frames::keeps_upright;
use vulcan_graph::scene::{
    self, BOOLEAN, CUT, EDIT_SUPPORTS, FILL, HOLES, MODEL, PLACE, PLATE, SKIN, SLICE, SUPPORTS,
};
use vulcan_graph::{
    Document, GestureId, KindId, Object, ObjectId, ParamDef, ParamName, ParamType, ParamValues,
    Unit, Value, built_in_name,
};
use vulcan_profile::MachineValues;

use crate::dock::Workspace;
use crate::editors::{
    EditorEnv, FieldValue, ParamEdit, Suffix, common_params, is_editable, show_field_axes,
    show_number_blank_at_zero, take_cancelled_gestures,
};
use crate::icons::ICON_FAMILY;
use crate::invoke::attach_label;
use crate::lists::{is_kind, kind_is, model_of};
use crate::panel_context::{follow_focus, scrolled_rows};
use crate::profiles::{
    ProfileText, Than, file_mark, keeps_resin_time, one_time_help, setting_names, time_difference,
};
use crate::property_heading::{group_rows, movement_heading, movement_row, rows_by_property};
use crate::shape::{self, fills, holes, paint};
use crate::shell_mod::{command_id, panel_id};
use crate::strings::define_texts;
use crate::support::{edit_list, rule_cards};
use crate::theme::{self, PANEL_MARGIN};
use crate::units::{self, display_number, suffix, to_display};
use crate::{Icon, PanelContext, PanelView, Strings, Text, labels};

#[cfg(test)]
mod tests;

define_texts! {
    enum SliceText {
        SaveToResin => "properties.save_to_resin" = "Save to resin",
        OneChange => "properties.one_change" = "1 change",
        /// Placeholder: `count`.
        Changes => "properties.changes" = "{count} changes",
        UndoChanges => "properties.undo_changes" = "Undo",
        /// Placeholder: `name`.
        ResetToResin => "properties.reset_to_resin" = "Reset {name} to the resin's value",
        ResetToResinHelp => "properties.reset_to_resin_help"
            = "Goes back to the value of the resin you chose.",
    }
}

define_texts! {
    enum SupportsText {
        FirstSets => "properties.first_supports_sets"
            = "Lift, raft and braces are set by the first Supports step.",
        SetInPlaceBefore => "properties.set_before_supports"
            = "Set tilt, scale and height in Tilt and size, before the supports.",
        SetWithTools => "properties.place_with_tools"
            = "Use the tools to tilt, scale or raise.",
        SetWithToolsHelp => "properties.place_with_tools_help"
            = "The tools add a Tilt and size step before the supports, so the supports are not resized.",
    }
}

/// The settings of a Place step after supports that would size the supports with the model.
const SCALE_OF_PLACE: [&str; 4] = ["scale_x", "scale_y", "scale_z", "scale_linked"];

/// The settings of a Supports step that only the first one of a model decides.
const OF_FIRST_SUPPORTS: [&str; 6] = [
    "lift",
    "raft",
    "raft_thickness",
    "braces",
    "brace_from",
    "on_model",
];

/// Whether a Supports step that is on stands before `step` in the chain of `model`.
fn supports_before(document: &Document, model: ObjectId, step: ObjectId) -> bool {
    scene::steps_of(document, model)
        .into_iter()
        .take_while(|&earlier| earlier != step)
        .any(|earlier| {
            is_kind(document, earlier, SUPPORTS)
                && document
                    .object(earlier)
                    .and_then(|object| object.value(&vulcan_graph::built_in_name("on")))
                    != Some(&Value::Bool(false))
        })
}

/// The plate of the project and its Slice step.
pub(crate) fn slice_step(document: &Document) -> Option<(ObjectId, ObjectId)> {
    let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
    let plate = document.objects_of_kind(&kind).next()?.id();
    let step = scene::steps_of(document, plate).into_iter().find(|&step| {
        document
            .object(step)
            .is_some_and(|object| kind_is(object, SLICE))
    })?;
    Some((plate, step))
}

/// Where the settings panel finds the setting it is asked to put the keyboard focus on.
fn fill_in_id() -> egui::Id {
    egui::Id::unique("properties.fill_in")
}

/// Where the window keeps the last frame that drew a panel with the settings of the Slice step.
fn in_view_id() -> egui::Id {
    egui::Id::unique("properties.in_view")
}

/// Notes that the panel being drawn can take the focus that [`fill_in`] asks for.
pub(crate) fn mark_in_view(ctx: &egui::Context) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| data.insert_temp(in_view_id(), frame));
}

/// The panel of the settings of the slice.
const PANEL_SLICE_SETTINGS: &str = "preview.settings";

/// Selects the Slice step and asks the settings panel in view to put the focus into its
/// `setting`. With no such panel in view, shows Preview with its Slice settings in sight.
pub(crate) fn fill_in(ctx: &egui::Context, cx: &mut PanelContext<'_>, setting: ParamName) {
    let Some((plate, step)) = slice_step(cx.session().editor().document()) else {
        return;
    };
    ctx.data_mut(|data| data.insert_temp(fill_in_id(), setting));
    let frame = ctx.cumulative_frame_nr();
    let seen: Option<u64> = ctx.data(|data| data.get_temp(in_view_id()));
    // A panel drawn after this one in a frame was last noted in the frame before.
    if seen.is_none_or(|seen| frame > seen + 1) {
        cx.reveal(Workspace::Preview, panel_id(PANEL_SLICE_SETTINGS));
    }
    let settings = [
        ("objects", Value::RefList(vec![plate])),
        ("step", Value::Ref(Some(step))),
    ]
    .into_iter()
    .map(|(name, value)| (vulcan_graph::built_in_name(name), value))
    .collect();
    cx.run_command(command_id("select.set"), settings, None);
}

/// The settings that have their own switches and commands, or that the program keeps for itself.
const HIDDEN: [&str; 16] = [
    "label",
    "mark",
    "on",
    "fold",
    "node",
    "version",
    "frozen",
    "kept_meshes",
    "kept_frames",
    "kept_key",
    "kept_roles",
    "kept_skins",
    "kept_spare",
    "kept_facts",
    "kept_time",
    "offset",
];

/// The view of the settings panel.
pub(crate) struct PropertiesView;

impl PanelView for PropertiesView {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        mark_in_view(ui.ctx());
        let session = cx.session();
        let shown = match session.selected_step() {
            Some(step) => vec![step],
            None => session.selection().ids().to_vec(),
        };
        theme::panel(ui, |ui| {
            scrolled_rows(ui, |ui| object_fields(ui, cx, &shown));
        });
    }
}

/// The command that writes a setting.
#[derive(Clone, Copy)]
enum Writer {
    Step(ObjectId),
    /// The plane and the kept side of a Cut step of a model, which its own command writes so
    /// that the second half follows.
    Cut(ObjectId, ObjectId),
    Objects,
}

impl Writer {
    /// The writer of the setting `name` of `objects`, or `None` when no command sets it.
    fn of(objects: &[&Object], name: &str) -> Option<Writer> {
        let is_step = |object: &&Object| object.kind().to_string().starts_with("step.");
        match objects {
            [step] if is_step(step) => Some(Writer::Step(step.id())),
            _ if objects.iter().any(is_step) => None,
            [_] => Some(Writer::Objects),
            // An edit of one axis starts from one object's value, so only whole values are set
            // on several.
            _ if matches!(name, "visible" | "colour" | "exposure") => Some(Writer::Objects),
            _ => None,
        }
    }

    fn command(self) -> CommandId {
        let id = match self {
            Writer::Step(_) => "step.set",
            Writer::Cut(..) => "shape.set_cut",
            Writer::Objects => "object.set",
        };
        CommandId::parse(id).expect("a built-in command id is valid")
    }

    /// The settings of the command that gives `setting` of `objects` the value `value`.
    fn settings(self, objects: &[ObjectId], setting: &ParamName, value: Value) -> ParamValues {
        let param = |name: &str| ParamName::new(name).expect("a built-in name is valid");
        let target = match self {
            Writer::Step(step) => (param("step"), Value::Ref(Some(step))),
            Writer::Cut(model, step) => {
                return [
                    (param("model"), Value::Ref(Some(model))),
                    (param("step"), Value::Ref(Some(step))),
                    (setting.clone(), Value::List(vec![value])),
                ]
                .into_iter()
                .collect();
            }
            Writer::Objects => (param("objects"), Value::RefList(objects.to_vec())),
        };
        [
            target,
            (param("name"), Value::Text(setting.as_str().to_owned())),
            (param("value"), value),
        ]
        .into_iter()
        .collect()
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
pub(crate) fn default_text(def: &ParamDef, value: &Value, strings: &Strings) -> String {
    let triple = |vector: glam::DVec3, unit: Unit| {
        let shown = |number| units::number(to_display(unit, number));
        let [x, y, z] = vector.to_array().map(shown);
        format!("{x} {y} {z} {}", suffix(unit))
    };
    match value {
        Value::Bool(true) => strings.text(Text::FieldOn).to_owned(),
        Value::Bool(false) => strings.text(Text::FieldOff).to_owned(),
        Value::Int(number) => number.to_string(),
        Value::Number { value, unit } => display_number(*unit, *value),
        Value::Point3(vector) => triple(*vector, Unit::Millimetre),
        Value::Rotation(vector) => triple(*vector, Unit::Radian),
        Value::Text(text) if !text.is_empty() => text.clone(),
        Value::Text(_) => strings.text(Text::FieldAutomatic).to_owned(),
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

/// The width of the revert arrow's column, in logical pixels.
const ARROW_WIDTH: f32 = 24.0;

/// The largest share of the panel's width the names of the settings take.
const LABEL_SHARE: f32 = 0.45;

/// A form narrower than this puts each field under its name.
const STACKED_BELOW: f32 = 200.0;

/// The widths of the two columns of the form, in logical pixels.
#[derive(Clone, Copy)]
struct Columns {
    label: f32,
    field: f32,
    /// Whether each field stands under its name, for a form too narrow to hold both in a row.
    stacked: bool,
}

impl Columns {
    /// The columns of a form over the settings `properties` in the width of `ui`: the names as
    /// wide as the widest of them, the fields all that is left beside the arrow.
    fn of<G>(ui: &egui::Ui, strings: &Strings, properties: &[(G, Vec<&ParamDef>)]) -> Columns {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let widest = properties
            .iter()
            .flat_map(|(_, defs)| defs)
            .map(|def| {
                let colour = egui::Color32::PLACEHOLDER;
                let text = shown_name(strings, def);
                ui.painter()
                    .layout_no_wrap(text, font.clone(), colour)
                    .size()
                    .x
            })
            .fold(0.0_f32, f32::max);
        let available = ui.available_width();
        if available < STACKED_BELOW {
            return Columns {
                label: available,
                field: available,
                stacked: true,
            };
        }
        let label = widest.ceil().min(available * LABEL_SHARE);
        let gaps = 2.0 * ui.spacing().item_spacing.x;
        let field = (available - label - gaps - ARROW_WIDTH).max(0.0);
        Columns {
            label,
            field,
            stacked: false,
        }
    }
}

/// The name of a setting as its row writes it, with the unit of a point or a rotation.
fn shown_name(strings: &Strings, def: &ParamDef) -> String {
    if let Some(row) = movement_row(def) {
        return row.name;
    }
    let name = def.label.as_str();
    let unit = match def.ty {
        // A direction has no unit.
        ParamType::Point3 if name == "Normal" => return name.to_owned(),
        ParamType::Point3 => Unit::Millimetre,
        ParamType::Rotation => Unit::Radian,
        _ => return name.to_owned(),
    };
    let args = [("name", name), ("unit", suffix(unit))];
    strings.format(Text::FieldRowUnit, &args)
}

/// Whether reverting to `default` means something to a person: empty text is no value to go back
/// to, except for a colour, where it stands for the automatic one.
fn goes_back(def: &ParamDef, default: &Value) -> bool {
    !matches!(default, Value::Text(text) if text.is_empty()) || def.name.as_str() == "colour"
}

/// Makes the fields of a setting of type `ty` fill `width`.
fn fill_width(ui: &mut egui::Ui, ty: &ParamType, width: f32) {
    let spacing = ui.spacing_mut();
    spacing.text_edit_width = width;
    spacing.combo_width = width;
    match ty {
        ParamType::Number { .. } | ParamType::Int { .. } => spacing.interact_size.x = width,
        ParamType::Point3 | ParamType::Rotation => {
            spacing.interact_size.x = ((width - 2.0 * spacing.item_spacing.x) / 3.0).floor();
        }
        _ => {}
    }
}

/// Draws the settings the objects `ids` share, and queues a command for each change.
pub(crate) fn object_fields(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, ids: &[ObjectId]) {
    let focus_wanted = cx.take_focus_request();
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
    let step_title = match existing[..] {
        [step] if first.kind().to_string().starts_with("step.") => Some(step),
        _ => None,
    };
    let title = if let Some(step) = step_title {
        labels::step_name(document, catalog, strings, step)
    } else if objects.len() == 1 {
        kind.map_or_else(|| first.kind().to_string(), |schema| schema.label.clone())
    } else {
        let count = objects.len().to_string();
        strings.format(Text::PropertiesObjects, &[("count", &count)])
    };
    let hint = step_title.and_then(|step| labels::step_hint(document, strings, step));
    if let [step] = existing[..]
        && let Some((plate, slice)) = slice_step(document)
        && step == slice
    {
        changes_line(ui, cx, plate, step);
    }
    let heading = ui.heading(title);
    if let Some(hint) = hint {
        heading.on_hover_text(hint);
    }
    // A Supports step shows its rules as cards above its other settings.
    let supports = match existing[..] {
        [step] if kind_is(first, SUPPORTS) => model_of(document, step).map(|model| (model, step)),
        _ => None,
    };
    if let Some((model, step)) = supports {
        rule_cards(ui, cx, model, step);
    }
    // An Edit supports step shows its hand edits.
    if let [step] = existing[..]
        && kind_is(first, EDIT_SUPPORTS)
        && let Some(model) = model_of(document, step)
    {
        edit_list(ui, cx, model, &[step]);
    }
    if let [id] = existing[..] {
        if kind_is(first, MODEL) {
            shape::model_notes(ui, cx, id);
        } else if kind_is(first, BOOLEAN) {
            shape::with_row(ui, cx, id);
        }
    }
    setting_rows(ui, cx, &existing, focus_wanted);
    if let [id] = existing[..]
        && kind_is(first, MODEL)
    {
        size_line(ui, cx, id);
    }
    if let [step] = existing[..] {
        if kind_is(first, HOLES) {
            holes::list(ui, cx, step);
        } else if kind_is(first, FILL) {
            fills::list(ui, cx, step);
        } else if kind_is(first, SKIN) {
            paint::line(ui, cx, step);
        } else if kind_is(first, CUT) {
            shape::cut_buttons(ui, cx, step);
        }
    }
}

/// The width, depth and height of the model `model` as it stands, which no field changes. Nothing
/// for a model without a shape.
fn size_line(ui: &mut egui::Ui, cx: &PanelContext<'_>, model: ObjectId) {
    let Some(around) = cx.world_box(model) else {
        return;
    };
    let strings = cx.strings();
    let [width, depth, height] = around.size().to_array().map(units::number);
    let args = [
        ("width", width.as_str()),
        ("depth", depth.as_str()),
        ("height", height.as_str()),
    ];
    ui.label(strings.format(Text::PropertiesSize, &args))
        .on_hover_text(strings.text(Text::PropertiesSizeHelp));
}

/// One line that counts the settings of the Slice step `step` that differ from the resin of
/// `plate`, with the buttons that save them to it and take them back. Nothing without such a
/// setting.
fn changes_line(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, plate: ObjectId, step: ObjectId) {
    let session = cx.session();
    let strings = cx.strings();
    let document = session.editor().document();
    let changed = changes(document, plate);
    let Some(resin) = picked_resin(document, plate).filter(|_| !changed.is_empty()) else {
        return;
    };
    let writer = Writer::Step(step);
    ui.horizontal_wrapped(|ui| {
        let text = if changed.len() == 1 {
            strings.text(SliceText::OneChange).to_owned()
        } else {
            let count = changed.len().to_string();
            strings.format(SliceText::Changes, &[("count", &count)])
        };
        ui.label(text)
            .on_hover_text(setting_names(strings, &changed));
        if ui.button(strings.text(SliceText::SaveToResin)).clicked() {
            cx.invoke(command_id("profile.save_from_project"));
        }
        let undo = egui::Button::new(strings.text(SliceText::UndoChanges));
        if ui
            .add_enabled(session.is_enabled(&writer.command()), undo)
            .clicked()
        {
            // One gesture makes one history entry of all the settings.
            let gesture = GestureId::fresh();
            for setting in &changed {
                if let Some(value) = resin.values.get(setting) {
                    let settings = writer.settings(&[], setting, value.clone());
                    cx.run_command(writer.command(), settings, Some(gesture));
                }
            }
        }
    });
}

/// A setting that gives a part a time of its own, where 0 s stands for another's time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OwnTime {
    /// The supports' time, of the Slice step.
    Supports,
    /// A model's time.
    Model,
}

impl OwnTime {
    /// The text of the empty box.
    fn empty(self) -> ProfileText {
        match self {
            OwnTime::Supports => ProfileText::SameAsModel,
            OwnTime::Model => ProfileText::SameAsResin,
        }
    }
}

/// What the plate's printer and resin mean for a time of its own.
struct PartTimes {
    /// The time of the resin, seconds; 0 where none is set.
    resin_s: f64,
    /// Why the printer gives every part the same time, if it does.
    one_time: Option<ProfileText>,
    slice: SliceInfo,
}

impl PartTimes {
    fn of(cx: &PanelContext<'_>) -> Option<PartTimes> {
        let document = cx.session().editor().document();
        let (plate, step) = slice_step(document)?;
        let resin_s = match document.object(step)?.value(&built_in_name("exposure")) {
            Some(&Value::Number { value, .. }) => value,
            _ => 0.0,
        };
        let one_time = machine(document, plate).and_then(|machine| one_time_help(&machine));
        Some(PartTimes {
            resin_s,
            one_time,
            slice: cx.slice(),
        })
    }

    /// That the file lights what the setting of `of` is for as long as another part, if it does.
    fn comes_out_same(&self, of: OwnTime, ids: &[ObjectId]) -> Option<ProfileText> {
        match of {
            OwnTime::Supports => self
                .slice
                .supports_same
                .then_some(ProfileText::ComesOutAsModel),
            OwnTime::Model => ids
                .iter()
                .any(|id| self.slice.same_times.contains(id))
                .then_some(ProfileText::ComesOutAsPart),
        }
    }

    /// Why the typed `values` of the setting of `of` are not what the parts get, if they are not.
    fn not_used(
        &self,
        cx: &PanelContext<'_>,
        of: OwnTime,
        ids: &[ObjectId],
        values: &[&Value],
    ) -> Option<String> {
        let typed = values
            .iter()
            .any(|value| matches!(value, &&Value::Number { value, .. } if value > 0.0));
        if !typed {
            return None;
        }
        let strings = cx.strings();
        if let Some(help) = self.one_time {
            return Some(strings.text(help).to_owned());
        }
        if !matches!(of, OwnTime::Model) {
            return None;
        }
        let lost = ids.iter().find(|id| self.slice.lost_times.contains(id))?;
        Some(keeps_resin_time(cx, *lost))
    }
}

/// Draws a field for each setting the objects `ids` share, and queues a command for each change.
/// `focus_wanted` puts the keyboard focus on the first of them that can be changed.
pub(crate) fn setting_rows(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    ids: &[ObjectId],
    mut focus_wanted: bool,
) {
    let session = cx.session();
    let strings = cx.strings();
    let document = session.editor().document();
    let objects: Vec<&Object> = ids.iter().filter_map(|id| document.object(*id)).collect();
    let existing: Vec<ObjectId> = objects.iter().map(|object| object.id()).collect();
    let Some(first) = objects.first() else {
        return;
    };
    let catalog = session.registry().catalog();
    let kind = catalog.kind(first.kind());
    let is_step = first.kind().to_string().starts_with("step.");
    let supports = match existing[..] {
        [step] if kind_is(first, SUPPORTS) => model_of(document, step).map(|model| (model, step)),
        _ => None,
    };
    let later = supports.is_some_and(|(model, step)| supports_before(document, model, step));
    // The model of a Place step after supports, which takes no tilt, scale or height.
    let on_supports = match existing[..] {
        [step] if kind_is(first, PLACE) => {
            model_of(document, step).filter(|&model| scene::follows_supports(document, model, step))
        }
        _ => None,
    };
    // Under a tilted parent the stored axes are not the plate's, so that any turn or move of such
    // a step would be a tilt or a height.
    let tilted =
        on_supports.is_some_and(|model| !keeps_upright(cx.evaluator().frames().start(model)));
    let slice = slice_step(document).filter(|&(_, step)| existing == [step]);
    let printer = slice.and_then(|(plate, _)| machine(document, plate));
    // The settings in use that the file writes otherwise, and what it writes.
    let (changed_in_file, in_file) = slice.map_or_else(Default::default, |(plate, _)| {
        (left_out(document, plate), written(document, plate))
    });
    let shown: Vec<&ParamDef> = common_params(&objects, catalog)
        .into_iter()
        .filter(|def| {
            let name = def.name.as_str();
            // A step's colour has its own command; an object's is set here.
            is_editable(&def.ty)
                && !HIDDEN.contains(&name)
                && !(is_step && name == "colour")
                && !(supports.is_some() && name == "rule_list")
                && !(later && OF_FIRST_SUPPORTS.contains(&name))
                && !(on_supports.is_some() && SCALE_OF_PLACE.contains(&name))
                && !(objects.len() == 1 && shape::unused(first, name))
                && printer
                    .as_ref()
                    .is_none_or(|printer| shown_for(printer, name, &changed_in_file))
        })
        .collect();
    let properties = kind
        .map(|schema| rows_by_property(&schema.params, &shown))
        .unwrap_or_default();
    let headed = properties.len() > 1;
    let resin = slice.and_then(|(plate, _)| picked_resin(document, plate));
    let fill: Option<ParamName> = slice.and_then(|_| ui.data(|data| data.get_temp(fill_in_id())));
    let columns = Columns::of(ui, strings, &properties);
    let models = objects.iter().all(|object| kind_is(object, MODEL));
    let times = (slice.is_some() || models)
        .then(|| PartTimes::of(cx))
        .flatten();
    for (group, defs) in properties {
        let wanted = fill
            .as_ref()
            .is_some_and(|fill| defs.iter().any(|def| &def.name == fill));
        let rows = |ui: &mut egui::Ui| {
            let mut layers = None;
            for def in defs {
                if let Some(heading) = movement_heading(strings, def, &mut layers) {
                    ui.weak(heading);
                }
                let writer = Writer::of(&objects, def.name.as_str()).map(|writer| match writer {
                    Writer::Step(step) if kind_is(first, CUT) => {
                        shape::owner(session, step).map_or(writer, |model| Writer::Cut(model, step))
                    }
                    _ => writer,
                });
                let enabled = writer.is_some_and(|writer| session.is_enabled(&writer.command()));
                let env = EditorEnv { strings, enabled };
                let values: Vec<&Value> = objects
                    .iter()
                    .filter_map(|object| object.value(&def.name))
                    .collect();
                let value = FieldValue::from_values(&values);
                // A setting of the resin is compared with the picked resin, whose empty values are
                // values to go back to as well.
                let held = resin.as_ref().and_then(|resin| resin.values.get(&def.name));
                let default = held
                    .or_else(|| {
                        let own = def.default.as_ref();
                        own.filter(|default| goes_back(def, default))
                    })
                    // A plane has no usual place to go back to.
                    .filter(|_| !shape::places_plane(first, def.name.as_str()))
                    .filter(|&default| enabled && values.iter().any(|&value| value != default));
                let name = def.label.as_str();
                let row_id = ui.make_persistent_id((cx.panel().to_string(), def.name.as_str()));
                let own_time = match def.name.as_str() {
                    "support_exposure" if slice.is_some() => Some(OwnTime::Supports),
                    "exposure" if models => Some(OwnTime::Model),
                    _ => None,
                };
                let write =
                    |cx: &mut PanelContext<'_>, edit: ParamEdit, gesture: Option<GestureId>| {
                        let current = values.first().copied();
                        if let (Some(writer), Some(value)) = (writer, edited(edit, current)) {
                            let settings = writer.settings(&existing, &def.name, value);
                            cx.run_command(writer.command(), settings, gesture);
                        }
                    };
                let row = |ui: &mut egui::Ui| {
                    let height = ui.spacing().interact_size.y;
                    let mut text = egui::RichText::new(shown_name(strings, def));
                    if default.is_some() {
                        text = text.strong();
                    }
                    let side = egui::Layout::left_to_right(egui::Align::Center);
                    let label = ui
                        .allocate_ui_with_layout(egui::vec2(columns.label, height), side, |ui| {
                            ui.set_min_width(columns.label);
                            ui.add(egui::Label::new(text).truncate())
                        })
                        .inner;
                    let down = egui::Layout::top_down(egui::Align::Min);
                    ui.allocate_ui_with_layout(egui::vec2(columns.field, height), down, |ui| {
                        ui.set_width(columns.field);
                        fill_width(ui, &def.ty, columns.field);
                        // A tilt is a turn about X or Y, a height a move along Z.
                        let open = match def.name.as_str() {
                            "turn" | "move" if tilted => [false; 3],
                            "turn" if on_supports.is_some() => [false, false, true],
                            "move" if on_supports.is_some() => [true, true, false],
                            _ => [true; 3],
                        };
                        let (change, response) = match own_time {
                            Some(of) => {
                                let empty = strings.text(of.empty());
                                show_number_blank_at_zero(ui, def, &value, &env, empty)
                            }
                            None => show_field_axes(ui, def, &value, &env, Suffix::Hidden, open),
                        };
                        attach_label(&response, &label, name, def);
                        // A box can be too narrow for its whole text.
                        if let FieldValue::Single(Value::Text(text)) = &value
                            && !text.is_empty()
                        {
                            response.clone().on_hover_text(text);
                        }
                        follow_focus(&response);
                        if focus_wanted && enabled {
                            response.request_focus();
                            focus_wanted = false;
                        }
                        if fill.as_ref() == Some(&def.name) && enabled {
                            response.request_focus();
                            // Focus given this way is not reported as gained, so nothing else
                            // scrolls to the box.
                            response.scroll_to_me(None);
                            ui.data_mut(|data| data.remove::<ParamName>(fill_in_id()));
                        }
                        if let Some(change) = change {
                            write(cx, change.edit, change.gesture);
                        }
                        if let (Some(of), Some(times)) = (own_time, &times) {
                            let than = match of {
                                OwnTime::Supports => Than::Exposure,
                                OwnTime::Model => Than::Resin,
                            };
                            if let Some(same) = times.comes_out_same(of, &existing) {
                                ui.weak(strings.text(same));
                            } else if let FieldValue::Single(Value::Number { value, .. }) = &value
                                && let Some(difference) =
                                    time_difference(strings, *value, times.resin_s, than)
                            {
                                ui.weak(difference);
                            }
                            if let Some(why) = times.not_used(cx, of, &existing, &values) {
                                let instead = match of {
                                    OwnTime::Supports => ProfileText::SameAsModel,
                                    OwnTime::Model => ProfileText::UsesResinTime,
                                };
                                ui.weak(strings.text(instead)).on_hover_text(why);
                            }
                        }
                        // A time of its own says what it means above.
                        if own_time.is_none()
                            && changed_in_file.contains(&def.name)
                            && let Some(printer) = &printer
                        {
                            let ending = MachineValues::of(printer).file_ending;
                            let no_place = no_place_for(printer, def.name.as_str());
                            let second = second_light_uses(printer, def.name.as_str());
                            let value = in_file.iter().find(|(name, _)| *name == def.name);
                            let value = value.map(|(_, value)| value);
                            let (mark, hint) =
                                file_mark(strings, &ending, def, no_place, second, value);
                            ui.weak(strings.text(mark)).on_hover_text(hint);
                        }
                        if let Some(default) = default {
                            let of_resin = held.is_some();
                            let text = match default {
                                Value::Number { value: 0.0, .. } if let Some(of) = own_time => {
                                    strings.text(of.empty()).to_owned()
                                }
                                Value::Text(text) if of_resin && text.is_empty() => {
                                    strings.text(Text::FieldNone).to_owned()
                                }
                                _ => default_text(def, default, strings),
                            };
                            // Under the difference from Exposure, the value names whose it is.
                            let text = match (own_time, &times) {
                                (Some(OwnTime::Supports), _) => {
                                    strings.format(ProfileText::OfResin, &[("value", &text)])
                                }
                                (Some(OwnTime::Model), Some(times)) if times.resin_s > 0.0 => {
                                    let value = units::display_number(Unit::Second, times.resin_s);
                                    strings.format(ProfileText::OfResin, &[("value", &value)])
                                }
                                _ => text,
                            };
                            ui.weak(text);
                        }
                        if is_step && let [step] = existing[..] {
                            shape::under_field(ui, cx, step, def.name.as_str());
                        }
                    });
                    if let Some(default) = default {
                        let family = egui::FontFamily::Name(ICON_FAMILY.into());
                        let arrow = egui::RichText::new(Icon::UNDO.0).family(family);
                        let args = [("name", name)];
                        let (reset, help) = if held.is_some() {
                            let reset = strings.format(SliceText::ResetToResin, &args);
                            (reset, strings.text(SliceText::ResetToResinHelp))
                        } else {
                            let reset = strings.format(Text::PropertiesReset, &args);
                            (reset, strings.text(Text::PropertiesResetHelp))
                        };
                        let response = ui.button(arrow).on_hover_text(help).accessible_name(&reset);
                        follow_focus(&response);
                        if response.clicked() {
                            write(cx, ParamEdit::Set(default.clone()), None);
                        }
                    }
                };
                // The widgets of a row are named by their panel and setting, so that a drag stays
                // with its setting while rows above come and go.
                let builder = egui::UiBuilder::new().scope_id(row_id);
                ui.scope_builder(builder, |ui| {
                    if columns.stacked {
                        ui.vertical(row);
                    } else {
                        ui.horizontal_top(row);
                    }
                });
            }
        };
        if headed && slice.is_some() {
            group_rows(ui, group, wanted, rows);
        } else {
            if headed {
                ui.add_space(f32::from(PANEL_MARGIN) / 2.0);
                ui.weak(&group.label);
            }
            rows(ui);
        }
    }
    if later {
        ui.label(strings.text(SupportsText::FirstSets));
    }
    if let Some(model) = on_supports {
        let note = match place_target(session, model) {
            PlaceTarget::Edit(_) => SupportsText::SetInPlaceBefore,
            PlaceTarget::NewAfter(_) => SupportsText::SetWithTools,
        };
        let shown = ui.label(strings.text(note));
        if matches!(note, SupportsText::SetWithTools) {
            shown.on_hover_text(strings.text(SupportsText::SetWithToolsHelp));
        }
    }
    for gesture in take_cancelled_gestures(ui.ctx()) {
        cx.cancel_gesture(gesture);
    }
}
