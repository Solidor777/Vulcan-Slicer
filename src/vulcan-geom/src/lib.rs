// SPDX-License-Identifier: AGPL-3.0-only
//! Shapes and the work on them: the triangle mesh, its welding, repair and convex hull, the
//! axis-aligned box, the outlines of horizontal cuts, the arranging of models on the plate and the
//! camera types.

pub mod arrange;
mod box3;
pub mod hull;
mod mesh;
pub mod outlines;
pub mod repair;
mod spot;
pub mod surface;
pub mod view;
pub mod weld;

pub use box3::{Box3, placed_bounds};
pub use mesh::{Mesh, MeshHash};
pub use spot::Spot;
