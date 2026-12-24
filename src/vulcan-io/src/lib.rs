// SPDX-License-Identifier: AGPL-3.0-only
//! STL reading and writing and the mesh file format.

mod error;
mod mesh_file;
mod mesh_store;
mod recycle;
mod safe_write;
mod stl;

pub use error::MeshIoError;
pub use mesh_file::{read_mesh, write_mesh};
pub use mesh_store::MeshStore;
pub use recycle::recycle;
pub use safe_write::write_beside;
pub use stl::{read_stl, write_stl};

vulcan_prof::group!(pub(crate) IO, "io");
