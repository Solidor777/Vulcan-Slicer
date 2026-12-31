// SPDX-License-Identifier: AGPL-3.0-only
//! The operations that steps run.

use std::sync::Arc;

use vulcan_graph::step::StepTypes;

mod boolean;
mod cut;
pub mod edit_supports;
mod fill;
mod holes;
mod hollow;
mod import;
mod made;
mod other_piece;
mod paint;
mod place;
mod repair;
mod skin;
mod slice;
pub mod supports;
#[cfg(test)]
mod tests;

pub use holes::HoleWalls;
pub use paint::paint_marks;
pub use slice::new_project;

/// The English text of each message of this crate by key, one list per module. `{name}` stands for
/// an argument.
pub const TEXTS: &[&[(&str, &str)]] = &[
    &import::TEXTS,
    &made::TEXTS,
    &hollow::TEXTS,
    &holes::TEXTS,
    &fill::TEXTS,
    &boolean::TEXTS,
    &cut::TEXTS,
    &repair::TEXTS,
    &supports::TEXTS,
    &edit_supports::TEXTS,
];

/// Adds the step types of this crate.
pub fn register(types: &mut StepTypes) {
    types.add(Arc::new(import::Import::new()));
    types.add(Arc::new(place::Place::new()));
    types.add(Arc::new(repair::Repair::new()));
    types.add(Arc::new(hollow::Hollow::new()));
    types.add(Arc::new(holes::Holes::new()));
    types.add(Arc::new(fill::FillStep::new()));
    types.add(Arc::new(boolean::Boolean::new()));
    types.add(Arc::new(cut::Cut::new()));
    types.add(Arc::new(other_piece::OtherPiece::new()));
    types.add(Arc::new(skin::SkinStep::new()));
    types.add(Arc::new(slice::Slice::new()));
    types.add(Arc::new(supports::SupportsStep));
    types.add(Arc::new(edit_supports::EditSupportsStep));
}
