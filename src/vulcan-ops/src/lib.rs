// SPDX-License-Identifier: AGPL-3.0-only
//! The operations that steps run.

use std::sync::Arc;

use vulcan_graph::step::StepTypes;

pub mod edit_supports;
mod import;
mod place;
mod repair;
mod slice;
pub mod supports;

pub use slice::new_project;

/// The English text of each message of this crate by key, one list per module. `{name}` stands for
/// an argument.
pub const TEXTS: &[&[(&str, &str)]] = &[
    &import::TEXTS,
    &repair::TEXTS,
    &supports::TEXTS,
    &edit_supports::TEXTS,
];

/// Adds the step types of this crate.
pub fn register(types: &mut StepTypes) {
    types.add(Arc::new(import::Import::new()));
    types.add(Arc::new(place::Place::new()));
    types.add(Arc::new(repair::Repair::new()));
    types.add(Arc::new(slice::Slice::new()));
    types.add(Arc::new(supports::SupportsStep));
    types.add(Arc::new(edit_supports::EditSupportsStep));
}
