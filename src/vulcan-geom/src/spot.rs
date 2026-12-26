// SPDX-License-Identifier: AGPL-3.0-only
//! A place on the surface of a model that holds through changes of its triangles.

use glam::DVec3;
use serde::{Deserialize, Serialize};

/// A place on a surface, its position and direction in the model's imported coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// The position, mm.
    pub at: DVec3,
    /// The direction the surface faces there, length 1.
    pub facing: DVec3,
    /// The number of the surface the place is on, as [`Mesh::origin`](crate::Mesh::origin) has it.
    pub origin: u32,
}
