// SPDX-License-Identifier: AGPL-3.0-only
//! Basic shapes: the triangle mesh, the axis-aligned box and the camera types.

mod box3;
mod mesh;
pub mod view;
pub mod weld;

pub use box3::{Box3, placed_bounds};
pub use mesh::{Mesh, MeshHash};
