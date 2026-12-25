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

/// The English text of each message of this crate, by key. `{name}` stands for an argument.
pub const TEXTS: [(&str, &str); 19] = [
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
    (
        edit_supports::NO_SUPPORTS,
        "The model has no supports, so the hand edits are not done.",
    ),
    (edit_supports::POINT_AT_MODEL, "Point at the model."),
    (edit_supports::NO_SUPPORT_HERE, "No support has a tip here."),
    (
        edit_supports::NO_ROOM_HERE,
        "There is no room for a support here.",
    ),
    (
        edit_supports::NO_BRACE_HERE,
        "No brace fits between these two supports.",
    ),
    (
        edit_supports::FOOT_IN_MODEL,
        "The foot would stand in the model.",
    ),
    (
        edit_supports::LEANS_TOO_FAR,
        "This support would lean too far.",
    ),
    (
        edit_supports::STOOD_ON,
        "Another support stands on this one.",
    ),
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
