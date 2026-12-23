// SPDX-License-Identifier: GPL-3.0-only
//! The groups a settings panel lays its rows out in.

use vulcan_graph::{ParamDef, ParamGroup, ParamSchema};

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
