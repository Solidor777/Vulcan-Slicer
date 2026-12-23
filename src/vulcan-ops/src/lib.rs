// SPDX-License-Identifier: AGPL-3.0-only
//! The operations that steps run.

use std::sync::Arc;

use vulcan_graph::step::StepTypes;

mod import;
mod place;

/// The English text of each message of this crate, by key. `{name}` stands for an argument.
pub const TEXTS: [(&str, &str); 1] = [(import::MESH_MISSING, "The mesh of {file} is missing.")];

/// Adds the step types of this crate.
pub fn register(types: &mut StepTypes) {
    types.add(Arc::new(import::Import::new()));
    types.add(Arc::new(place::Place::new()));
}
