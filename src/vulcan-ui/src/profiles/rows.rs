// SPDX-License-Identifier: AGPL-3.0-only
//! The settings of one profile, a row each, with what differs from the saved value and what is
//! still to be done.

use std::collections::{BTreeMap, BTreeSet};

use egui::Ui;
use vulcan_graph::{ParamName, ParamType, Value};
use vulcan_profile::{Field, Group, Profile, fields};

use super::ProfileText;
use crate::editors::{Suffix, show_field_with, show_number_blank_at_zero};
use crate::icons::{ICON_FAMILY, Icon};
use crate::invoke::{attach_label, edited};
use crate::properties::default_text;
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

/// Draws the rows of `saved` under `edits` and takes the person's changes into `edits`.
pub(super) fn rows(
    ui: &mut Ui,
    strings: &Strings,
    saved: &Profile,
    edits: &mut Edits,
    filter: &Filter<'_>,
) {
    let wanted = filter.find.to_lowercase();
    let draft = edits.draft(saved);
    let missing = draft.missing();
    let font = egui::TextStyle::Body.resolve(ui.style());
    // The names stand in a column as wide as the widest, so that the values line up.
    let column = fields(saved.kind)
        .iter()
        .map(|field| {
            let label = field.def.label.clone();
            let colour = egui::Color32::PLACEHOLDER;
            let text = ui.painter().layout_no_wrap(label, font.clone(), colour);
            text.size().x
        })
        .fold(0.0_f32, f32::max)
        .ceil();
    let mut group = None;
    for field in fields(saved.kind) {
        let name = &field.def.name;
        // The window's heading names the machine a resin is for.
        if name.as_str() == "machine"
            || !field.def.label.to_lowercase().contains(&wanted)
            || (filter.changed_only && !edits.values.contains_key(name))
        {
            continue;
        }
        if field.group != group {
            group = field.group;
            if let Some(group) = group {
                ui.weak(strings.text(group_text(group)));
            }
        }
        let needed = missing.iter().any(|missing| missing.def.name == *name);
        row(ui, strings, field, column, (saved, &draft), needed, edits);
    }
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
    }
}

fn row(
    ui: &mut Ui,
    strings: &Strings,
    field: &Field,
    column: f32,
    (saved, draft): (&Profile, &Profile),
    needed: bool,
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
        let mut text = egui::RichText::new(label_text);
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
            enabled: true,
        };
        let current = FieldValue::Single(value.clone());
        let (change, response) = if field.zero_is_empty {
            show_number_blank_at_zero(ui, def, &current, &env)
        } else {
            show_field_with(ui, def, &current, &env, Suffix::Shown)
        };
        attach_label(&response, &label, label_text, def);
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
        if needed {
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
            ui.weak(strings.text(ProfileText::Check));
            let confirm = strings.format(ProfileText::Confirm, &args);
            if ui
                .button(strings.text(ProfileText::Ok))
                .accessible_name(&confirm)
                .clicked()
            {
                edits.confirmed.insert(def.name.clone());
            }
        }
    });
}
