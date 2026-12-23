// SPDX-License-Identifier: AGPL-3.0-only
//! STL reading and writing and the mesh file format.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

mod error;
mod mesh_file;
mod mesh_store;
mod stl;

pub use error::MeshIoError;
pub use mesh_file::{read_mesh, write_mesh};
pub use mesh_store::MeshStore;
pub use stl::{read_stl, write_stl};

vulcan_prof::group!(pub(crate) IO, "io");

/// Writes the file as `<name>.part` beside `path` and renames it to `path`, so that `path` is
/// never half written.
pub(crate) fn write_beside(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), MeshIoError>,
) -> Result<(), MeshIoError> {
    let failed = |error| MeshIoError::io(path, &error);
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let mut out = BufWriter::new(File::create(&part).map_err(failed)?);
    write(&mut out)?;
    out.flush().map_err(failed)?;
    drop(out);
    fs::rename(&part, path).map_err(failed)
}
