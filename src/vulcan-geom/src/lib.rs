// SPDX-License-Identifier: AGPL-3.0-only
//! Basic shapes: the triangle mesh, the axis-aligned box and the camera types.

pub mod arrange;
mod box3;
pub mod hull;
mod mesh;
pub mod outlines;
pub mod repair;
pub mod view;
pub mod weld;

pub use box3::{Box3, placed_bounds};
pub use mesh::{Mesh, MeshHash};
