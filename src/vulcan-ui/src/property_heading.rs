// SPDX-License-Identifier: GPL-3.0-only
//! The groups a settings panel lays its rows out in.

use vulcan_graph::{ParamDef, ParamGroup, ParamSchema};

use crate::Strings;
use crate::strings::define_texts;

define_texts! {
    pub(crate) enum MovementText {
        Bottom => "movement.bottom_layers" = "Bottom layers",
        Normal => "movement.normal_layers" = "Normal layers",
    }
}

/// A setting of the movement as its row shows it under the heading of the layers it is for.
pub(crate) struct MovementRow {
    pub(crate) heading: MovementText,
    /// The name without the word for the layers, which the heading says.
    pub(crate) name: String,
}

/// The row of `def` when it is a movement of the bottom or the normal layers.
pub(crate) fn movement_row(def: &ParamDef) -> Option<MovementRow> {
    let (layers, rest) = def.name.as_str().split_once('_')?;
    let heading = match layers {
        "bottom" => MovementText::Bottom,
        "normal" => MovementText::Normal,
        _ => return None,
    };
    let moves = ["lift_", "return_", "rest_"];
    if !moves.iter().any(|start| rest.starts_with(start)) {
        return None;
    }
    let mut name = match def.label.strip_prefix("Bottom ") {
        Some(name) => name.to_owned(),
        None => def.label.clone(),
    };
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    Some(MovementRow { heading, name })
}

/// The heading that goes over the row of `def`, when the row before it, under `last`, had
/// another. `last` is left as the heading `def` is under.
pub(crate) fn movement_heading<'a>(
    strings: &'a Strings,
    def: &ParamDef,
    last: &mut Option<MovementText>,
) -> Option<&'a str> {
    let heading = movement_row(def).map(|row| row.heading);
    let new = heading.filter(|_| heading != *last);
    *last = heading;
    new.map(|heading| strings.text(heading))
}

/// Draws the rows of `group` under its name, which shuts and opens them; `open` opens them now.
pub(crate) fn group_rows(
    ui: &mut egui::Ui,
    group: &ParamGroup,
    open: bool,
    rows: impl FnOnce(&mut egui::Ui),
) {
    let salt = ("property", group.id.to_string());
    if open {
        // A group opened this way is open at once, so that a row in it can be scrolled to.
        ui.ctx()
            .animate_bool_with_time(ui.make_persistent_id(egui::IdSalt::new(&salt)), true, 0.0);
    }
    egui::CollapsingHeader::new(egui::RichText::new(&group.label).weak())
        .id_salt(salt)
        .default_open(true)
        .open(open.then_some(true))
        .show_unindented(ui, rows);
}

/// The groups of `schema` that hold at least one of `shown`, each with those of its settings,
/// in the schema's order.
pub(crate) fn rows_by_property<'a>(
    schema: &'a ParamSchema,
    shown: &[&'a ParamDef],
) -> Vec<(&'a ParamGroup, Vec<&'a ParamDef>)> {
    schema
        .groups()
        .iter()
        .filter_map(|group| {
            let rows: Vec<&'a ParamDef> = group
                .params
                .iter()
                .filter_map(|name| shown.iter().copied().find(|def| &def.name == name))
                .collect();
            (!rows.is_empty()).then_some((group, rows))
        })
        .collect()
}
