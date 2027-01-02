// SPDX-License-Identifier: AGPL-3.0-only
//! The settings of one profile, a row each, with what differs from the saved value and what is
//! still to be done.

use std::collections::{BTreeMap, BTreeSet};

use egui::Ui;
use vulcan_cmd::plate::{missing, no_place_for, second_light_uses, shown, tried, ways};
use vulcan_cmd::slice::TimesWay;
use vulcan_graph::{ParamDef, ParamName, ParamType, ParamValues, Value, built_in_name};
use vulcan_profile::{Field, Group, Kind, Profile, fields};

use super::{ProfileText, Than, file_mark, time_difference};
use crate::editors::{Suffix, show_choice_closed, show_field_with, show_number_blank_at_zero};
use crate::icons::{ICON_FAMILY, Icon};
use crate::invoke::{attach_label, edited};
use crate::properties::default_text;
use crate::property_heading::{movement_heading, movement_row};
use crate::units::suffix;
use crate::{EditorEnv, FieldValue, Strings};

/// What the window holds of a profile that is not saved yet.
#[derive(Debug, Default)]
pub(super) struct Edits {
    /// The settings given another value.
    pub(super) values: BTreeMap<ParamName, Value>,
    /// The settings whose check mark the person has confirmed.
    pub(super) confirmed: BTreeSet<ParamName>,
}

impl Edits {
    /// Forgets what `saved` already holds.
    pub(super) fn settle(&mut self, saved: &Profile) {
        self.values
            .retain(|name, value| saved.values.get(name) != Some(value));
        self.confirmed.retain(|name| saved.to_check.contains(name));
    }

    /// `saved` with these edits.
    pub(super) fn draft(&self, saved: &Profile) -> Profile {
        let mut draft = saved.clone();
        for (name, value) in &self.values {
            draft.values.insert(name.clone(), value.clone());
        }
        draft.to_check.retain(|name| {
            !self.confirmed.contains(name) && draft.values.get(name) == saved.values.get(name)
        });
        draft
    }

    /// The settings that saving writes.
    pub(super) fn changed(&self) -> BTreeSet<&ParamName> {
        self.values.keys().chain(&self.confirmed).collect()
    }
}

/// Which rows are listed.
pub(super) struct Filter<'a> {
    /// Text the setting's label holds.
    pub(super) find: &'a str,
    /// Only the settings with another value.
    pub(super) changed_only: bool,
}

/// The resin settings that the files of the resin's printer cannot hold as they are.
pub(super) struct Marks {
    /// The ending of those files, without the point.
    pub(super) ending: String,
    pub(super) settings: Vec<ParamName>,
    /// The values those files state.
    pub(super) written: Vec<(ParamName, Value)>,
    /// The grey that the faintest grey, one of `settings`, is raised to.
    pub(super) raised: Option<u8>,
    /// Whether those files give every part of a layer the same time.
    pub(super) one_time: Option<ProfileText>,
    /// Whether they light the supports as long as the model though the two times differ.
    pub(super) supports_same: bool,
}

/// What the printer of the profile shown means for the rows.
pub(super) struct Printer<'a> {
    /// The marks of a resin's settings.
    pub(super) marks: Option<&'a Marks>,
    /// The resin's machine, whose files say which settings are shown and needed.
    pub(super) machine: Option<&'a Profile>,
    /// Whether the machine shown is the plate's and the plate's parts have two times on it.
    pub(super) second_time: bool,
}

/// Draws the rows of `saved` under `edits` and takes the person's changes into `edits`. A resin's
/// needed settings are those that the files of its machine have room for.
pub(super) fn rows(
    ui: &mut Ui,
    strings: &Strings,
    saved: &Profile,
    edits: &mut Edits,
    filter: &Filter<'_>,
    printer: &Printer<'_>,
) {
    let wanted = filter.find.to_lowercase();
    let draft = edits.draft(saved);
    let missing = missing(printer.machine, &draft);
    let font = egui::TextStyle::Body.resolve(ui.style());
    // The names stand in a column as wide as the widest, so that the values line up.
    let column = fields(saved.kind)
        .iter()
        .map(|field| {
            let label = shown_name(&field.def);
            let colour = egui::Color32::PLACEHOLDER;
            let text = ui.painter().layout_no_wrap(label, font.clone(), colour);
            text.size().x
        })
        .fold(0.0_f32, f32::max)
        .ceil();
    // Only the older Anycubic files come in versions.
    let versioned = draft.values.get(&built_in_name("file_type"))
        == Some(&Value::Choice("anycubic".to_owned()));
    let mut group = None;
    let mut layers = None;
    for field in fields(saved.kind) {
        let name = &field.def.name;
        // The window's heading names the machine a resin is for.
        if name.as_str() == "machine"
            || !field.def.label.to_lowercase().contains(&wanted)
            || (filter.changed_only && !edits.values.contains_key(name))
            || (name.as_str() == "file_version" && !versioned)
            || printer.machine.is_some_and(|machine| {
                let left_out = printer.marks.map_or(&[][..], |marks| &marks.settings);
                !shown(machine, name.as_str(), left_out)
            })
        {
            continue;
        }
        if field.group != group {
            footer(ui, strings, group, &draft, printer.second_time);
            group = field.group;
            if let Some(group) = group {
                ui.weak(strings.text(group_text(group)));
            }
        }
        if let Some(heading) = movement_heading(strings, &field.def, &mut layers) {
            ui.weak(heading);
        }
        let state = State {
            needed: missing.iter().any(|missing| missing.def.name == *name),
            off: off_without_tines(&draft.values, name),
            left_out: printer.marks.filter(|marks| marks.settings.contains(name)),
            no_place: printer
                .machine
                .is_some_and(|machine| no_place_for(machine, name.as_str())),
            second_light: printer
                .machine
                .is_some_and(|machine| second_light_uses(machine, name.as_str())),
            one_time: printer.marks.and_then(|marks| marks.one_time),
            supports_same: printer.marks.is_some_and(|marks| marks.supports_same),
        };
        row(ui, strings, field, column, (saved, &draft), &state, edits);
        if name.as_str() == "times_in_layer" && goo_lit_again(&draft.values) {
            ui.weak(strings.text(ProfileText::GooAgain));
        }
        let grey = Value::Choice("grey".to_owned());
        if name.as_str() == "times_in_layer" && draft.values.get(name) == Some(&grey) {
            ui.weak(strings.text(ProfileText::GreyUntried));
        }
    }
    footer(ui, strings, group, &draft, printer.second_time);
}

/// The name of a setting as its row writes it.
fn shown_name(def: &ParamDef) -> String {
    movement_row(def).map_or_else(|| def.label.clone(), |row| row.name)
}

/// The line under the settings of `group` that says what has not been tried yet.
fn footer(
    ui: &mut Ui,
    strings: &Strings,
    group: Option<Group>,
    draft: &Profile,
    second_time: bool,
) {
    let text = match group {
        Some(Group::PrintFile) if draft.kind == Kind::Machine && (!tried(draft) || second_time) => {
            ProfileText::Untried
        }
        Some(Group::Fin) => ProfileText::FinUntried,
        _ => return,
    };
    ui.weak(strings.text(text));
}

/// Whether `values` are of a .goo printer that lights a layer again for a second time.
fn goo_lit_again(values: &ParamValues) -> bool {
    let chosen = |name: &str, id: &str| {
        values.get(&built_in_name(name)) == Some(&Value::Choice(id.to_owned()))
    };
    chosen("file_type", "goo") && chosen("times_in_layer", "again")
}

/// Whether the setting `name` does nothing, as the tines are off in `values`.
pub(crate) fn off_without_tines(values: &ParamValues, name: &ParamName) -> bool {
    values.get(&built_in_name("tines")) == Some(&Value::Bool(false))
        && matches!(name.as_str(), "gap" | "tine_distance")
}

/// What a row says of its setting besides the value.
struct State<'a> {
    /// The setting has to be filled in and is not.
    needed: bool,
    /// The setting does nothing while the tines are off.
    off: bool,
    /// The files of the resin's printer cannot hold the value as it is.
    left_out: Option<&'a Marks>,
    /// The files of the machine have no place for the setting.
    no_place: bool,
    /// A second light of a layer rests by the setting, which the files have no place for.
    second_light: bool,
    /// Why the files of the resin's printer give every part the same time, if they do.
    one_time: Option<ProfileText>,
    /// The files of the resin's printer light the supports as long as the model.
    supports_same: bool,
}

fn group_text(group: Group) -> ProfileText {
    match group {
        Group::Exposure => ProfileText::Exposure,
        Group::Movement => ProfileText::Movement,
        Group::AntiAliasing => ProfileText::AntiAliasing,
        Group::Resin => ProfileText::ResinGroup,
        Group::Size => ProfileText::Size,
        Group::More => ProfileText::More,
        Group::Limits => ProfileText::Limits,
        Group::Fin => ProfileText::Fin,
        Group::PrintFile => ProfileText::PrintFile,
    }
}

fn row(
    ui: &mut Ui,
    strings: &Strings,
    field: &Field,
    column: f32,
    (saved, draft): (&Profile, &Profile),
    state: &State<'_>,
    edits: &mut Edits,
) {
    let def = &field.def;
    let (Some(value), Some(before)) = (draft.values.get(&def.name), saved.values.get(&def.name))
    else {
        return;
    };
    let label_text = def.label.as_str();
    let args = [("name", label_text)];
    let changed = value != before;
    // The widgets of a row are named by their setting, so that a drag stays with it while rows
    // above come and go.
    let builder = egui::UiBuilder::new().scope_id(ui.make_persistent_id(def.name.as_str()));
    let line = |ui: &mut Ui| {
        let mut text = egui::RichText::new(shown_name(def));
        if changed {
            text = text.strong();
        }
        let size = egui::vec2(column, ui.spacing().interact_size.y);
        let side = egui::Layout::left_to_right(egui::Align::Center);
        let label = ui
            .allocate_ui_with_layout(size, side, |ui| {
                ui.set_min_width(column);
                ui.add(egui::Label::new(text).extend())
            })
            .inner;
        let env = EditorEnv {
            strings,
            enabled: !state.off,
        };
        let current = FieldValue::Single(value.clone());
        let number = matches!(def.ty, ParamType::Number { .. });
        let support = def.name.as_str() == "support_exposure";
        let empty = if support {
            strings.text(ProfileText::SameAsModel)
        } else {
            ""
        };
        let (change, response) = if field.zero_is_empty && number {
            show_number_blank_at_zero(ui, def, &current, &env, empty)
        } else if def.name.as_str() == "times_in_layer" {
            let ways = ways(draft);
            show_choice_closed(ui, def, &current, &env, &|id| {
                let way = match id {
                    "again" => TimesWay::Again,
                    "second" => TimesWay::Second,
                    "grey" => TimesWay::Grey,
                    _ => return None,
                };
                (!ways.contains(&way)).then(|| strings.text(ProfileText::CannotHold).to_owned())
            })
        } else {
            show_field_with(ui, def, &current, &env, Suffix::Shown)
        };
        attach_label(&response, &label, label_text, def);
        // A box can be too narrow for its whole text.
        if let Value::Text(text) = value
            && !text.is_empty()
        {
            response.clone().on_hover_text(text);
        }
        if state.off {
            response.on_disabled_hover_text(strings.text(ProfileText::TinesOff));
        }
        // An empty box states no unit of its own.
        if let ParamType::Number { unit, .. } = def.ty
            && field.zero_is_empty
            && empty.is_empty()
            && matches!(value, Value::Number { value: 0.0, .. })
        {
            ui.weak(suffix(unit));
        }
        if let Some(change) = change {
            let value = edited(&current, &change.edit);
            edits.values.insert(def.name.clone(), value);
        }
        let typed = match value {
            Value::Number { value, .. } if support => *value,
            _ => 0.0,
        };
        let resin_s = match draft.values.get(&built_in_name("exposure")) {
            Some(&Value::Number { value, .. }) => value,
            _ => 0.0,
        };
        if support && state.supports_same {
            ui.weak(strings.text(ProfileText::ComesOutAsModel));
        } else if let Some(difference) = time_difference(strings, typed, resin_s, Than::Exposure) {
            ui.weak(difference);
        }
        if let Some(help) = state.one_time.filter(|_| typed > 0.0) {
            ui.weak(strings.text(ProfileText::SameAsModel))
                .on_hover_text(strings.text(help));
        } else if let Some(marks) = state.left_out {
            let raised = marks
                .raised
                .filter(|_| def.name.as_str() == "faintest_grey");
            let (mark, hint) = match raised {
                Some(grey) => {
                    let value = grey.to_string();
                    let hint = strings.format(ProfileText::RaisedHint, &[("value", &value)]);
                    (ProfileText::Raised, hint)
                }
                None => {
                    let written = marks.written.iter().find(|(name, _)| *name == def.name);
                    let written = written.map(|(_, value)| value);
                    let (no_place, second) = (state.no_place, state.second_light);
                    file_mark(strings, &marks.ending, def, no_place, second, written)
                }
            };
            ui.weak(strings.text(mark)).on_hover_text(hint);
        }
        if state.needed {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                strings.text(ProfileText::Needed),
            );
        }
        if changed {
            let old = default_text(def, before, strings);
            ui.weak(strings.format(ProfileText::Was, &[("value", &old)]));
            let family = egui::FontFamily::Name(ICON_FAMILY.into());
            let arrow = egui::RichText::new(Icon::UNDO.0).family(family);
            let reset = strings.format(ProfileText::Reset, &args);
            if ui
                .button(arrow)
                .on_hover_text(&reset)
                .accessible_name(&reset)
                .clicked()
            {
                edits.values.remove(&def.name);
            }
        }
        if draft.to_check.contains(&def.name) {
            ui.weak(strings.text(ProfileText::Check))
                .on_hover_text(strings.text(ProfileText::CheckHelp));
            let confirm = strings.format(ProfileText::Confirm, &args);
            if ui
                .button(strings.text(ProfileText::Ok))
                .on_hover_text(strings.text(ProfileText::OkHelp))
                .accessible_name(&confirm)
                .clicked()
            {
                edits.confirmed.insert(def.name.clone());
            }
        }
    };
    ui.scope_builder(builder, |ui| ui.horizontal(line));
}
