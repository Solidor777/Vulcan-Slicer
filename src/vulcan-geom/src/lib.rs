// SPDX-License-Identifier: AGPL-3.0-only
//! Shapes and the work on them: the triangle mesh, its welding, repair and convex hull, the
//! axis-aligned box, the outlines of horizontal cuts, the arranging of models on the plate, places
//! on a surface and sets of faces, painted areas and skins, and the camera types.

pub mod anchor;
pub mod arrange;
mod box3;
mod buckets;
mod faces;
pub mod hull;
pub mod mass;
mod mesh;
pub mod outlines;
pub mod paint;
pub mod repair;
pub mod skin;
mod spot;
pub mod surface;
pub mod view;
pub mod weld;

pub use box3::{Box3, placed_bounds};
pub use buckets::Buckets;
pub use faces::FaceSet;
pub use mesh::{INSIDE, Mesh, MeshHash};
pub use spot::Spot;
