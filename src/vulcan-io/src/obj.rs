// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Wavefront OBJ. The format carries no units; values are millimetres.
//!
//! Format: <https://paulbourke.net/dataformats/obj/>. Reading is `tobj`, which also cuts faces
//! into triangles; it has no writer.

use std::fs::{self, File};
use std::io::{BufReader, Cursor, Write};
use std::path::Path;

use glam::{DAffine3, DVec3};

use self::lines::ObjLines;
use crate::error::file_name;
use crate::models::Body;
use crate::stl::Watched;
use crate::{MeshIoError, NotRead, ReadFile, WriteModel, write_beside};

mod lines;

/// Lines written between two calls of `step`.
const STEP_LINES: usize = 4096;

/// Reads each object of an OBJ file as a model, with the diffuse colour of its material.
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
    let mut lines = ObjLines::new(BufReader::new(&mut watched));
    let options = tobj::LoadOptions {
        triangulate: true,
        ignore_points: true,
        ignore_lines: true,
        ..tobj::LoadOptions::default()
    };
    let loaded = tobj::load_obj_buf(&mut lines, &options, |mtl| load_mtl(path, mtl));
    let rejected = lines.rejected();
    let names = lines.names().to_vec();
    drop(lines);
    if watched.stopped {
        return Err(MeshIoError::Stopped);
    }
    let (parts, materials) =
        loaded.map_err(|error| malformed(path, rejected.unwrap_or_else(|| error.to_string())))?;
    // A material file that cannot be read leaves the models without colour.
    build(path, &parts, &materials.unwrap_or_default(), &names)
}

fn malformed(path: &Path, reason: String) -> MeshIoError {
    MeshIoError::Malformed {
        file: file_name(path),
        format: "OBJ",
        reason,
    }
}

/// Reads one `mtllib` beside the OBJ, ignoring one that is not there. `tobj` splits on a space
/// alone, so a tab-separated line gives an empty path; the model's `.mtl` is tried.
fn load_mtl(obj: &Path, mtl: &Path) -> tobj::MTLLoadResult {
    let own = obj.with_extension("mtl");
    let found = [Some(mtl), own.file_name().map(Path::new)]
        .into_iter()
        .flatten()
        .filter(|name| !name.as_os_str().is_empty())
        .find_map(|name| fs::read(obj.with_file_name("").join(name)).ok());
    let Some(bytes) = found else {
        return Ok((Vec::new(), Default::default()));
    };
    tobj::load_mtl_buf(&mut Cursor::new(bytes))
}

/// The models of the parts `tobj` gives. It starts a part at each object and at each change of
/// material, and names it with the object's number in `names`.
fn build(
    path: &Path,
    parts: &[tobj::Model],
    materials: &[tobj::Material],
    names: &[String],
) -> Result<ReadFile, MeshIoError> {
    let mut read = ReadFile {
        models: Vec::new(),
        not_read: Vec::new(),
    };
    for object in parts.chunk_by(|a, b| a.name == b.name) {
        // Faces before the first `o` line have the name that `tobj` gives them.
        let number = object[0].name.parse::<usize>().ok();
        let mut body = Body {
            name: number
                .and_then(|number| names.get(number))
                .cloned()
                .unwrap_or_default(),
            colour: None,
            vertices: Vec::new(),
            faces: Vec::new(),
            places: vec![DAffine3::IDENTITY],
        };
        for part in object {
            let mesh = &part.mesh;
            let base = body.vertices.len() as u32;
            for corner in mesh.positions.as_chunks::<3>().0 {
                let corner = DVec3::from_array(corner.map(f64::from));
                if !corner.is_finite() {
                    return Err(malformed(path, "a vertex is not finite".to_owned()));
                }
                body.vertices.push(corner);
            }
            body.faces.extend(
                mesh.indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|face| face.map(|index| base + index)),
            );
            if !mesh.vertex_color.is_empty() {
                read.not_read.push(NotRead::VertexColours);
            }
            if let Some(material) = mesh.material_id.and_then(|id| materials.get(id)) {
                paint(material, &mut body.colour, &mut read.not_read);
            }
        }
        body.place(&mut read.models);
    }
    Ok(read)
}

/// Takes the colour of a material that faces of an object use.
fn paint(material: &tobj::Material, colour: &mut Option<[u8; 3]>, not_read: &mut Vec<NotRead>) {
    let textures = [
        &material.ambient_texture,
        &material.diffuse_texture,
        &material.specular_texture,
        &material.normal_texture,
        &material.shininess_texture,
        &material.dissolve_texture,
    ];
    if textures.iter().any(|texture| texture.is_some()) {
        not_read.push(NotRead::Textures);
    }
    if let Some(diffuse) = material.diffuse {
        let diffuse = diffuse.map(|channel| (channel * 255.0).round() as u8);
        if *colour.get_or_insert(diffuse) != diffuse {
            not_read.push(NotRead::MixedMaterials);
        }
    }
}

/// Writes each model as an object of its own, without colour.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub(crate) fn write(
    path: &Path,
    models: &[WriteModel],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), MeshIoError> {
    let failed = |error| MeshIoError::io(path, &error);
    write_beside(path, failed, |out| {
        // OBJ counts the vertices of the whole file, from 1.
        let mut base = 1;
        for (done, model) in models.iter().enumerate() {
            let mesh = model.joined();
            let lines = mesh.vertices.len() + mesh.faces.len();
            let mut share = |line: usize| {
                let share = (done as f32 + line as f32 / lines as f32) / models.len() as f32;
                if !line.is_multiple_of(STEP_LINES) || step(share) {
                    Ok(())
                } else {
                    Err(MeshIoError::Stopped)
                }
            };
            writeln!(out, "o {}", model.name).map_err(failed)?;
            for (line, v) in mesh.vertices.iter().enumerate() {
                share(line)?;
                writeln!(out, "v {} {} {}", v.x, v.y, v.z).map_err(failed)?;
            }
            for (line, face) in mesh.faces.iter().enumerate() {
                share(mesh.vertices.len() + line)?;
                let [a, b, c] = face.map(|index| base + index as usize);
                writeln!(out, "f {a} {b} {c}").map_err(failed)?;
            }
            base += mesh.vertices.len();
        }
        Ok(())
    })
}
