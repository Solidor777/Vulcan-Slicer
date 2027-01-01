// SPDX-License-Identifier: AGPL-3.0-only
//! The settings of one profile, a row each, with what differs from the saved value and what is
//! still to be done.

use std::collections::{BTreeMap, BTreeSet};

use egui::Ui;
use vulcan_cmd::plate::{missing, tried};
use vulcan_graph::{ParamDef, ParamName, ParamType, ParamValues, Value, built_in_name};
use vulcan_profile::{Field, Group, Kind, Profile, fields};

use super::ProfileText;
use crate::editors::{Suffix, show_field_with, show_number_blank_at_zero};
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

/// The resin settings that the files of the plate's machine cannot hold as they are.
pub(super) struct Marks {
    /// The ending of those files, without the point.
    pub(super) ending: String,
    pub(super) settings: Vec<ParamName>,
    /// The grey that the faintest grey, one of `settings`, is raised to.
    pub(super) raised: Option<u8>,
}

/// Draws the rows of `saved` under `edits` and takes the person's changes into `edits`. A resin's
/// needed settings are those that the files of `machine`, the plate's, have room for.
pub(super) fn rows(
    ui: &mut Ui,
    strings: &Strings,
    saved: &Profile,
    edits: &mut Edits,
    filter: &Filter<'_>,
    marks: Option<&Marks>,
    machine: Option<&Profile>,
) {
    let wanted = filter.find.to_lowercase();
    let draft = edits.draft(saved);
    let missing = missing(machine, &draft);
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
        {
            continue;
        }
        if field.group != group {
            footer(ui, strings, group, &draft);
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
            left_out: marks.filter(|marks| marks.settings.contains(name)),
        };
        row(ui, strings, field, column, (saved, &draft), &state, edits);
    }
    footer(ui, strings, group, &draft);
}

/// The name of a setting as its row writes it.
fn shown_name(def: &ParamDef) -> String {
    movement_row(def).map_or_else(|| def.label.clone(), |row| row.name)
}

/// The line under the settings of `group` that says what has not been tried yet.
fn footer(ui: &mut Ui, strings: &Strings, group: Option<Group>, draft: &Profile) {
    let text = match group {
        Some(Group::PrintFile) if draft.kind == Kind::Machine && !tried(draft) => {
            ProfileText::Untried
        }
        Some(Group::Fin) => ProfileText::FinUntried,
        _ => return,
    };
    ui.weak(strings.text(text));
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
    /// The files of the plate's machine cannot hold the value as it is.
    left_out: Option<&'a Marks>,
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
    ui.horizontal(|ui| {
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
        let (change, response) = if field.zero_is_empty && number {
            show_number_blank_at_zero(ui, def, &current, &env)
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
            && matches!(value, Value::Number { value: 0.0, .. })
        {
            ui.weak(suffix(unit));
        }
        if let Some(change) = change {
            let value = edited(&current, &change.edit);
            edits.values.insert(def.name.clone(), value);
        }
        if let Some(marks) = state.left_out {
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
                    let args = [("ending", marks.ending.as_str())];
                    let hint = strings.format(ProfileText::NotInEnding, &args);
                    (ProfileText::NotInFile, hint)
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
    });
}
