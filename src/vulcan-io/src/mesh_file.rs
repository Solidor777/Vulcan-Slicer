// SPDX-License-Identifier: AGPL-3.0-only
//! The mesh file: the magic `VMSH`, a version, then sections of a 4-byte tag, a 64-bit length and
//! that many bytes of zstd data. `VERT` holds the corners as `f32` triples in millimetres and
//! `FACE` the triangles as `u32` triples. `ORIG`, written only for a mesh that has them, holds
//! the numbers of the faces as `u32`. All numbers are little-endian.
//!
//! Compression: Zstandard, RFC 8878.

use std::io::{self, Read, Write};

use glam::Vec3;
use vulcan_geom::Mesh;

use crate::{IO, MeshIoError};

#[cfg(test)]
mod tests;

const MAGIC: &[u8; 4] = b"VMSH";
const VERSION: u32 = 1;
const VERTICES: &[u8; 4] = b"VERT";
const FACES: &[u8; 4] = b"FACE";
const ORIGINS: &[u8; 4] = b"ORIG";
const LEVEL: i32 = 3;

/// Writes `mesh` in the mesh file format.
pub fn write_mesh(out: &mut dyn Write, mesh: &Mesh) -> io::Result<()> {
    vulcan_prof::scope!(IO, "io.write_mesh");
    out.write_all(MAGIC)?;
    out.write_all(&VERSION.to_le_bytes())?;
    let corners = mesh.vertices.iter().flat_map(|corner| corner.to_array());
    write_section(out, VERTICES, corners.flat_map(f32::to_le_bytes).collect())?;
    let indices = mesh.faces.as_flattened().iter();
    write_section(out, FACES, indices.flat_map(|i| i.to_le_bytes()).collect())?;
    if !mesh.origins.is_empty() {
        let origins = mesh.origins.iter().flat_map(|origin| origin.to_le_bytes());
        write_section(out, ORIGINS, origins.collect())?;
    }
    Ok(())
}

fn write_section(out: &mut dyn Write, tag: &[u8; 4], data: Vec<u8>) -> io::Result<()> {
    let packed = zstd::encode_all(data.as_slice(), LEVEL)?;
    out.write_all(tag)?;
    out.write_all(&(packed.len() as u64).to_le_bytes())?;
    out.write_all(&packed)
}

/// Reads a mesh file. Sections with an unknown tag are skipped.
pub fn read_mesh(input: &mut dyn Read) -> Result<Mesh, MeshIoError> {
    vulcan_prof::scope!(IO, "io.read_mesh");
    sections(input).map_err(|error| MeshIoError::Io {
        file: "The mesh data".to_owned(),
        reason: error.to_string(),
    })
}

fn sections(input: &mut dyn Read) -> io::Result<Mesh> {
    let mut header = [0; 8];
    input.read_exact(&mut header)?;
    if header[..4] != MAGIC[..] || header[4..] != VERSION.to_le_bytes() {
        return Err(invalid("it is not a version 1 mesh file"));
    }
    let (mut vertices, mut faces) = (None, None);
    let mut origins = Vec::new();
    loop {
        let mut head = Vec::new();
        (&mut *input).take(12).read_to_end(&mut head)?;
        if head.is_empty() {
            break;
        }
        let (tag, length) = head
            .split_first_chunk::<4>()
            .and_then(|(tag, rest)| Some((tag, u64::from_le_bytes(rest.try_into().ok()?))))
            .ok_or_else(|| invalid("a section heading is cut short"))?;
        let mut packed = Vec::new();
        (&mut *input).take(length).read_to_end(&mut packed)?;
        if packed.len() as u64 != length {
            return Err(invalid("a section is cut short"));
        }
        match tag {
            VERTICES => {
                let corner = |v: [[u8; 4]; 3]| Vec3::from_array(v.map(f32::from_le_bytes));
                vertices = Some(triples(&packed)?.into_iter().map(corner).collect());
            }
            FACES => {
                let face = |v: [[u8; 4]; 3]| v.map(u32::from_le_bytes);
                faces = Some(triples(&packed)?.into_iter().map(face).collect());
            }
            ORIGINS => origins = numbers(&packed)?,
            _ => {}
        }
    }
    match (vertices, faces) {
        (Some(vertices), Some(faces)) => Ok(Mesh::new(vertices, faces).with_origins(origins)),
        _ => Err(invalid("a section is missing")),
    }
}

/// Unpacks a section into `u32` numbers.
fn numbers(packed: &[u8]) -> io::Result<Vec<u32>> {
    let data = zstd::decode_all(packed)?;
    let (numbers, odd_bytes) = data.as_chunks::<4>();
    if !odd_bytes.is_empty() {
        return Err(invalid("a section does not hold whole numbers"));
    }
    Ok(numbers.iter().copied().map(u32::from_le_bytes).collect())
}

/// Unpacks a section into triples of 4-byte numbers.
fn triples(packed: &[u8]) -> io::Result<Vec<[[u8; 4]; 3]>> {
    let data = zstd::decode_all(packed)?;
    let (numbers, odd_bytes) = data.as_chunks::<4>();
    let (triples, odd_numbers) = numbers.as_chunks::<3>();
    if !odd_bytes.is_empty() || !odd_numbers.is_empty() {
        return Err(invalid("a section does not hold whole triples"));
    }
    Ok(triples.to_vec())
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
