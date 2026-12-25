// SPDX-License-Identifier: AGPL-3.0-only
//! Stanford PLY, text or binary. The format carries no units; values are millimetres.
//!
//! Format: <https://paulbourke.net/dataformats/ply/>. Reading and writing is `ply-rs-bw`.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use glam::{DAffine3, DVec3};
use ply_rs_bw::parser::{Parser, Reader};
use ply_rs_bw::ply::{
    Addable, ElementDef, Encoding, Header, Property, PropertyAccess, PropertyAccessResult,
    PropertyDef, PropertyType, ScalarType,
};
use ply_rs_bw::writer::Writer;

use crate::error::file_name;
use crate::models::Body;
use crate::stl::Watched;
use crate::{MeshIoError, NotRead, ReadFile, WriteModel, write_beside};

/// Elements written between two calls of `step`.
const STEP_ELEMENTS: usize = 4096;

/// One element of any kind, kept to what a mesh needs of it.
struct Row {
    /// The position of a vertex, not a number where the file gives none.
    at: [f64; 3],
    /// The vertices of a face.
    indices: Vec<u32>,
}

impl PropertyAccess for Row {
    fn new() -> Self {
        Self {
            at: [f64::NAN; 3],
            indices: Vec::new(),
        }
    }

    fn set_property(&mut self, name: &str, property: Property) -> PropertyAccessResult {
        match name {
            "x" | "y" | "z" => {
                let value = match property {
                    Property::Char(value) => value.into(),
                    Property::UChar(value) => value.into(),
                    Property::Short(value) => value.into(),
                    Property::UShort(value) => value.into(),
                    Property::Int(value) => value.into(),
                    Property::UInt(value) => value.into(),
                    Property::Float(value) => value.into(),
                    Property::Double(value) => value,
                    _ => return PropertyAccessResult::Ignored,
                };
                self.at[usize::from(name.as_bytes()[0] - b'x')] = value;
            }
            // A negative index becomes one past every vertex, which is refused.
            "vertex_indices" | "vertex_index" => {
                self.indices = match property {
                    Property::ListChar(list) => list.into_iter().map(|i| i as u32).collect(),
                    Property::ListUChar(list) => list.into_iter().map(u32::from).collect(),
                    Property::ListShort(list) => list.into_iter().map(|i| i as u32).collect(),
                    Property::ListUShort(list) => list.into_iter().map(u32::from).collect(),
                    Property::ListInt(list) => list.into_iter().map(|i| i as u32).collect(),
                    Property::ListUInt(list) => list,
                    _ => return PropertyAccessResult::Ignored,
                };
            }
            _ => return PropertyAccessResult::Ignored,
        }
        PropertyAccessResult::Set
    }

    fn get_float(&self, name: &str) -> Option<f32> {
        let axis = ["x", "y", "z"].iter().position(|&axis| axis == name)?;
        Some(self.at[axis] as f32)
    }

    fn get_list_uint(&self, _name: &str) -> Option<&[u32]> {
        Some(&self.indices)
    }
}

/// Reads the vertices and faces of a PLY file as one model. A face of more than three corners is
/// cut into a fan of triangles.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub(crate) fn read(
    path: &Path,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<ReadFile, MeshIoError> {
    let failed = |error| MeshIoError::io(path, &error);
    let file = File::open(path).map_err(failed)?;
    let len = file.metadata().map_err(failed)?.len();
    let mut watched = Watched::new(file, len, step);
    let read = parse(&mut Reader::new(BufReader::new(&mut watched)));
    if watched.stopped {
        return Err(MeshIoError::Stopped);
    }
    read.map_err(|reason| MeshIoError::Malformed {
        file: file_name(path),
        format: "PLY",
        reason,
    })
}

fn parse(reader: &mut Reader<BufReader<&mut Watched<'_>>>) -> Result<ReadFile, String> {
    let parser = Parser::<Row>::new();
    let header = parser
        .read_header(reader)
        .map_err(|error| error.to_string())?;
    let mut body = Body {
        name: String::new(),
        colour: None,
        vertices: Vec::new(),
        faces: Vec::new(),
        places: vec![DAffine3::IDENTITY],
    };
    // Every element is read, since the next one starts where it ends.
    for (name, element) in &header.elements {
        let rows = parser
            .read_payload_for_element(reader, element, &header)
            .map_err(|error| error.to_string())?;
        match name.as_str() {
            "vertex" => {
                for row in rows {
                    let corner = DVec3::from_array(row.at);
                    if !corner.is_finite() {
                        return Err("a vertex lacks a finite position".to_owned());
                    }
                    body.vertices.push(corner);
                }
            }
            "face" => {
                for Row { indices, .. } in rows {
                    let Some((&first, rest)) = indices.split_first() else {
                        continue;
                    };
                    body.faces
                        .extend(rest.windows(2).map(|pair| [first, pair[0], pair[1]]));
                }
            }
            _ => {}
        }
    }
    let count = body.vertices.len();
    if let Some(index) = body.faces.iter().flatten().find(|&&i| i as usize >= count) {
        return Err(format!("a face names vertex {index} of {count}"));
    }
    let mut read = ReadFile {
        models: Vec::new(),
        not_read: not_read(&header),
    };
    body.place(&mut read.models);
    Ok(read)
}

/// The colours and texture coordinates that the header declares.
fn not_read(header: &Header) -> Vec<NotRead> {
    header
        .elements
        .iter()
        .flat_map(|(_, element)| element.properties.iter())
        .filter_map(|(name, _)| match name.as_str() {
            "red" | "diffuse_red" => Some(NotRead::VertexColours),
            "s" | "u" | "texture_u" | "texcoord" => Some(NotRead::Textures),
            _ => None,
        })
        .collect()
}

/// Writes all models joined into one binary little-endian file.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub(crate) fn write(
    path: &Path,
    models: &[WriteModel],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), MeshIoError> {
    let failed = |error| MeshIoError::io(path, &error);
    let meshes: Vec<_> = models.iter().map(WriteModel::joined).collect();
    let vertices: usize = meshes.iter().map(|mesh| mesh.vertices.len()).sum();
    let faces: usize = meshes.iter().map(|mesh| mesh.faces.len()).sum();

    let mut vertex = ElementDef::new("vertex".to_owned());
    vertex.count = vertices;
    for axis in ["x", "y", "z"] {
        let kind = PropertyType::Scalar(ScalarType::Float);
        vertex
            .properties
            .add(PropertyDef::new(axis.to_owned(), kind));
    }
    let mut face = ElementDef::new("face".to_owned());
    face.count = faces;
    let kind = PropertyType::List(ScalarType::UChar, ScalarType::UInt);
    face.properties
        .add(PropertyDef::new("vertex_indices".to_owned(), kind));
    let mut header = Header::new();
    header.encoding = Encoding::BinaryLittleEndian;
    header.elements.add(vertex.clone());
    header.elements.add(face.clone());

    write_beside(path, failed, |out| {
        let writer = Writer::<Row>::new();
        writer.write_header(out, &header).map_err(failed)?;
        let mut done = 0_usize;
        let mut share = || {
            let go = !done.is_multiple_of(STEP_ELEMENTS)
                || step(done as f32 / (vertices + faces) as f32);
            done += 1;
            if go {
                Ok(())
            } else {
                Err(MeshIoError::Stopped)
            }
        };
        let mut row = Row::new();
        for corner in meshes.iter().flat_map(|mesh| &mesh.vertices) {
            share()?;
            row.at = corner.as_dvec3().to_array();
            writer
                .write_little_endian_element(out, &row, &vertex)
                .map_err(failed)?;
        }
        // The faces of each mesh count from the first vertex of the file.
        let mut base = 0;
        for mesh in &meshes {
            for corners in &mesh.faces {
                share()?;
                row.indices.clear();
                row.indices.extend(corners.map(|index| base + index));
                writer
                    .write_little_endian_element(out, &row, &face)
                    .map_err(failed)?;
            }
            base += mesh.vertices.len() as u32;
        }
        Ok(())
    })
}
