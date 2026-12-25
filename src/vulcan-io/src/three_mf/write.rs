// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Writing models as a 3MF package (3MF Core Specification).

use std::io::{self, Seek, Write};
use std::path::Path;

use quick_xml::escape::escape;
use vulcan_geom::Mesh;
use zip::CompressionMethod;
use zip::result::ZipError;
use zip::write::{SimpleFileOptions, ZipWriter};

use crate::{MeshIoError, WriteModel, write_beside};

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"#;

/// What a 3MF's metadata names as its writer.
const APPLICATION: &str = concat!("Vulcan Slicer ", env!("CARGO_PKG_VERSION"));

/// The id of the one group of base materials; the objects are numbered after it.
const MATERIALS: usize = 1;

/// Bytes of XML one vertex or one triangle takes at most, to know when the part needs Zip64:
/// an `f32` printed without exponent runs to 48 characters, three of them in a vertex.
const MOST_BYTES_PER_ELEMENT: u64 = 170;

/// Vertices or triangles written between two calls of `step`.
const STEP_ELEMENTS: usize = 4096;

/// Why writing ended early.
enum Stop {
    Asked,
    Zip(ZipError),
}

impl From<ZipError> for Stop {
    fn from(error: ZipError) -> Self {
        Stop::Zip(error)
    }
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Stop::Zip(ZipError::Io(error))
    }
}

/// Writes `models` to `path`, each as one object placed once, its parts' transforms worked
/// into the corners.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub(crate) fn write(
    path: &Path,
    models: &[WriteModel],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), MeshIoError> {
    let failed = |error: io::Error| MeshIoError::io(path, &error);
    write_beside(path, failed, |out| {
        package(models, out, step).map_err(|error| match error {
            Stop::Asked => MeshIoError::Stopped,
            Stop::Zip(ZipError::Io(error)) => failed(error),
            Stop::Zip(error) => failed(io::Error::other(error)),
        })
    })
}

fn package(
    models: &[WriteModel],
    sink: impl Write + Seek,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), Stop> {
    let elements: usize = (models.iter().flat_map(|model| &model.parts))
        .map(|(mesh, _)| mesh.vertices.len() + mesh.faces.len())
        .sum();
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut zip = ZipWriter::new(sink);
    zip.start_file("[Content_Types].xml", deflated)?;
    zip.write_all(CONTENT_TYPES.as_bytes())?;
    zip.start_file("_rels/.rels", deflated)?;
    zip.write_all(RELATIONSHIPS.as_bytes())?;
    let large = elements as u64 * MOST_BYTES_PER_ELEMENT >= u64::from(u32::MAX);
    zip.start_file("3D/3dmodel.model", deflated.large_file(large))?;
    let mut done = 0_usize;
    let mut progress = || {
        let go = !done.is_multiple_of(STEP_ELEMENTS) || step(done as f32 / elements as f32);
        done += 1;
        go.then_some(()).ok_or(Stop::Asked)
    };
    let mut out = io::BufWriter::new(&mut zip);
    model(models, &mut out, &mut progress)?;
    out.flush()?;
    drop(out);
    zip.finish()?;
    Ok(())
}

/// The root model part: the colours as base materials, and each model an object of type
/// `model` placed once in the build.
fn model(
    models: &[WriteModel],
    out: &mut impl Write,
    progress: &mut impl FnMut() -> Result<(), Stop>,
) -> Result<(), Stop> {
    writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;
    writeln!(
        out,
        r#"<model unit="millimeter" xml:lang="und" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">"#
    )?;
    writeln!(
        out,
        r#"<metadata name="Application">{}</metadata>"#,
        escape(APPLICATION)
    )?;
    writeln!(out, "<resources>")?;
    if models.iter().any(|model| model.colour.is_some()) {
        writeln!(out, r#"<basematerials id="{MATERIALS}">"#)?;
        for (name, [r, g, b]) in models.iter().filter_map(|m| Some((&m.name, m.colour?))) {
            writeln!(
                out,
                r##"<base name="{}" displaycolor="#{r:02X}{g:02X}{b:02X}"/>"##,
                escape(name.as_str())
            )?;
        }
        writeln!(out, "</basematerials>")?;
    }
    let mut material = 0;
    for (index, model) in models.iter().enumerate() {
        let property = model.colour.map(|_| {
            material += 1;
            material - 1
        });
        let id = MATERIALS + 1 + index;
        object(id, &model.name, property, &model.joined(), out, progress)?;
    }
    writeln!(out, "</resources>\n<build>")?;
    for index in 0..models.len() {
        writeln!(out, r#"<item objectid="{}"/>"#, MATERIALS + 1 + index)?;
    }
    writeln!(out, "</build>\n</model>")?;
    Ok(())
}

/// Writes `mesh` as object `id`, coloured by the base material at `material`.
fn object(
    id: usize,
    name: &str,
    material: Option<usize>,
    mesh: &Mesh,
    out: &mut impl Write,
    progress: &mut impl FnMut() -> Result<(), Stop>,
) -> Result<(), Stop> {
    write!(
        out,
        r#"<object id="{id}" type="model" name="{}""#,
        escape(name)
    )?;
    if let Some(index) = material {
        write!(out, r#" pid="{MATERIALS}" pindex="{index}""#)?;
    }
    writeln!(out, "><mesh><vertices>")?;
    for vertex in &mesh.vertices {
        progress()?;
        // `Display` of an `f32` is the shortest text that reads back to it, never an exponent.
        writeln!(
            out,
            r#"<vertex x="{}" y="{}" z="{}"/>"#,
            vertex.x, vertex.y, vertex.z
        )?;
    }
    writeln!(out, "</vertices><triangles>")?;
    for &[a, b, c] in &mesh.faces {
        progress()?;
        // The core specification requires the three indices of a triangle to be distinct.
        if a != b && b != c && a != c {
            writeln!(out, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#)?;
        }
    }
    writeln!(out, "</triangles></mesh></object>")?;
    Ok(())
}
