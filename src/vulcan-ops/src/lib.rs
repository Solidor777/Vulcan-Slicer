// SPDX-License-Identifier: AGPL-3.0-only
//! The operations that steps run.

use std::sync::Arc;

use vulcan_graph::step::StepTypes;

mod import;
mod place;
mod repair;
mod slice;
pub mod supports;

pub use slice::new_project;

/// The English text of each message of this crate, by key. `{name}` stands for an argument.
pub const TEXTS: [(&str, &str); 11] = [
    (import::MESH_MISSING, "The mesh of {file} is missing."),
    (
        repair::STILL_OPEN,
        "Could not close this model: {count} open edges are left. The model was not changed.",
    ),
    (
        repair::STILL_OPEN_ONE,
        "Could not close this model: 1 open edge is left. The model was not changed.",
    ),
    (
        supports::NO_SUPPORT_TYPE,
        "There is no support type named {name}.",
    ),
    (
        supports::RAFT_LEFT_OUT,
        "The raft is left out, because the model rises less than the raft is thick.",
    ),
    (
        supports::UNSUPPORTED[0].1,
        "1 spot could not be supported: no room for a tip.",
    ),
    (
        supports::UNSUPPORTED[0].2,
        "{count} spots could not be supported: no room for a tip.",
    ),
    (
        supports::UNSUPPORTED[1].1,
        "1 spot could not be supported: there is nothing below to stand on.",
    ),
    (
        supports::UNSUPPORTED[1].2,
        "{count} spots could not be supported: there is nothing below to stand on.",
    ),
    (
        supports::UNSUPPORTED[2].1,
        "1 spot could not be supported: the surface is not there.",
    ),
    (
        supports::UNSUPPORTED[2].2,
        "{count} spots could not be supported: the surface is not there.",
    ),
];

/// Adds the step types of this crate.
pub fn register(types: &mut StepTypes) {
    types.add(Arc::new(import::Import::new()));
    types.add(Arc::new(place::Place::new()));
    types.add(Arc::new(repair::Repair::new()));
    types.add(Arc::new(slice::Slice::new()));
    types.add(Arc::new(supports::SupportsStep));
}
