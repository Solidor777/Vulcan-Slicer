// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Binary and text STL. The format carries no units; values are millimetres.
//!
//! Format: <https://en.wikipedia.org/wiki/STL_(file_format)>.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;

use crate::error::file_name;
use crate::{IO, MeshIoError, write_beside};

#[cfg(test)]
mod tests;

/// Never starts with `solid`, which readers take for the start of a text file.
const HEADER: &[u8] = b"Vulcan Slicer";

/// Triangles written between two calls of `step`.
const STEP_FACES: usize = 4096;

/// The file being read. Each read first gives `step` the share of the file read so far.
struct Watched<'a> {
    file: File,
    position: u64,
    len: u64,
    stopped: bool,
    step: &'a mut dyn FnMut(f32) -> bool,
}

impl Read for Watched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stopped = self.stopped || !(self.step)(self.position as f32 / self.len as f32);
        if self.stopped {
            return Err(io::Error::other("stopped"));
        }
        let count = self.file.read(buffer)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for Watched<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.position = self.file.seek(to)?;
        Ok(self.position)
    }
}

/// Reads a binary or text STL file. Each triangle gets three corners of its own, and the normals
/// in the file are ignored: the order of the corners gives the orientation.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub fn read_stl(path: &Path, step: &mut dyn FnMut(f32) -> bool) -> Result<Mesh, MeshIoError> {
    vulcan_prof::scope!(IO, "io.read_stl");
    let failed = |error| MeshIoError::io(path, &error);
    let file = File::open(path).map_err(failed)?;
    let len = file.metadata().map_err(failed)?.len();
    let no_triangles = || MeshIoError::NoTriangles {
        file: file_name(path),
    };
    if len == 0 {
        return Err(no_triangles());
    }
    let mut watched = Watched {
        file,
        position: 0,
        len,
        stopped: false,
        step,
    };
    let mesh = triangles(&mut watched);
    if watched.stopped {
        return Err(MeshIoError::Stopped);
    }
    let mesh = mesh.map_err(|error| match error.kind() {
        io::ErrorKind::UnexpectedEof => MeshIoError::TooShort {
            file: file_name(path),
        },
        io::ErrorKind::InvalidData => MeshIoError::NotStl {
            file: file_name(path),
        },
        _ => failed(error),
    })?;
    if mesh.is_empty() {
        return Err(no_triangles());
    }
    Ok(mesh)
}

fn triangles(source: &mut Watched<'_>) -> io::Result<Mesh> {
    let mut mesh = Mesh::default();
    for triangle in stl_io::create_stl_reader(source)? {
        let base = mesh.vertices.len() as u32;
        let corners = triangle?.vertices;
        mesh.vertices
            .extend(corners.map(|corner| Vec3::from_array(corner.0)));
        mesh.faces.push([base, base + 1, base + 2]);
    }
    Ok(mesh)
}

/// Writes all bodies, each moved by its transform, into one binary STL file. The file is written
/// as `<name>.part` beside `path` and then renamed.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub fn write_stl(
    path: &Path,
    bodies: &[(Arc<Mesh>, DAffine3)],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), MeshIoError> {
    vulcan_prof::scope!(IO, "io.write_stl");
    let failed = |error| MeshIoError::io(path, &error);
    let total: usize = bodies.iter().map(|(mesh, _)| mesh.faces.len()).sum();
    write_beside(path, |out| {
        let mut header = [0; 80];
        header[..HEADER.len()].copy_from_slice(HEADER);
        out.write_all(&header).map_err(failed)?;
        out.write_all(&(total as u32).to_le_bytes())
            .map_err(failed)?;
        let mut done = 0;
        for (mesh, transform) in bodies {
            // A mirroring transform turns triangles inside out unless two corners swap.
            let mirrored = transform.matrix3.determinant() < 0.0;
            for face in 0..mesh.faces.len() {
                if done % STEP_FACES == 0 && !step(done as f32 / total as f32) {
                    return Err(MeshIoError::Stopped);
                }
                let [a, mut b, mut c] = mesh
                    .corners(face)
                    .map(|corner| transform.transform_point3(corner.as_dvec3()).as_vec3());
                if mirrored {
                    std::mem::swap(&mut b, &mut c);
                }
                let normal = (b - a).cross(c - a).normalize_or_zero();
                let mut record = [0; 50];
                let values = [normal, a, b, c].into_iter().flat_map(|v| v.to_array());
                for (slot, value) in record.as_chunks_mut::<4>().0.iter_mut().zip(values) {
                    *slot = value.to_le_bytes();
                }
                out.write_all(&record).map_err(failed)?;
                done += 1;
            }
        }
        Ok(())
    })
}
