// SPDX-License-Identifier: AGPL-3.0-only
//! Reading and writing model files (STL, OBJ, PLY, 3MF, AMF and FBX) and the mesh file format.

mod amf;
mod error;
mod fbx;
mod mesh_file;
mod mesh_store;
mod models;
mod obj;
mod package;
mod ply;
mod recycle;
mod safe_write;
mod stl;
mod three_mf;
mod xml;

pub use error::{MeshIoError, file_name, io_failure};
pub use mesh_store::MeshStore;
pub use models::{
    Format, NotRead, ReadCopy, ReadFile, ReadModel, WriteModel, read_models, write_models,
};
pub use recycle::recycle;
pub use safe_write::write_beside;
pub use stl::{read_stl, write_stl};

vulcan_prof::group!(pub(crate) IO, "io");
