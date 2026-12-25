// SPDX-License-Identifier: AGPL-3.0-only
//! The operations that steps run.

use std::sync::Arc;

use vulcan_graph::step::StepTypes;

mod import;
mod place;
mod repair;
mod slice;

pub use slice::new_project;

/// The English text of each message of this crate, by key. `{name}` stands for an argument.
pub const TEXTS: [(&str, &str); 3] = [
    (import::MESH_MISSING, "The mesh of {file} is missing."),
    (
        repair::STILL_OPEN,
        "Could not close this model: {count} open edges are left. The model was not changed.",
    ),
    (
        repair::STILL_OPEN_ONE,
        "Could not close this model: 1 open edge is left. The model was not changed.",
    ),
];

/// Adds the step types of this crate.
pub fn register(types: &mut StepTypes) {
    types.add(Arc::new(import::Import::new()));
    types.add(Arc::new(place::Place::new()));
    types.add(Arc::new(repair::Repair::new()));
    types.add(Arc::new(slice::Slice::new()));
}
