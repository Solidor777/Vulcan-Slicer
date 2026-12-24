// SPDX-License-Identifier: AGPL-3.0-only
//! Writing binary FBX 7.4: one mesh, one material and one node per model, in millimetres with
//! Z up.

use std::io::{Seek, Write};
use std::path::Path;

use fbxcel::low::FbxVersion;
use fbxcel::writer::v7400::binary::{AttributesWriter, FbxFooter, Result, Writer};
use vulcan_geom::Mesh;

use crate::{MeshIoError, WriteModel, write_beside};

/// The axes of the file, each with its sign: Z up, -Y to the front, X to the right.
const AXES: [(&str, i32); 6] = [
    ("UpAxis", 2),
    ("UpAxisSign", 1),
    ("FrontAxis", 1),
    ("FrontAxisSign", -1),
    ("CoordAxis", 0),
    ("CoordAxisSign", 1),
];

/// The unit of the file in centimetres, which is how FBX states it: a millimetre.
const UNIT: f64 = 0.1;

/// The kinds of object a model is made of.
const KINDS: [&str; 3] = ["Geometry", "Model", "Material"];

/// Writes each model as a node with a mesh and a material, which has the model's colour.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub(crate) fn write(
    path: &Path,
    models: &[WriteModel],
    step: &mut dyn FnMut(f32) -> bool,
) -> std::result::Result<(), MeshIoError> {
    let failed = |error| MeshIoError::io(path, &error);
    let broken = |error: fbxcel::writer::v7400::binary::Error| match error {
        fbxcel::writer::v7400::binary::Error::Io(error) => failed(error),
        error => MeshIoError::Io {
            file: crate::error::file_name(path),
            reason: error.to_string(),
        },
    };
    write_beside(path, failed, |out| {
        let mut writer = Writer::new(out, FbxVersion::V7_4).map_err(broken)?;
        head(&mut writer, models.len()).map_err(broken)?;
        writer.new_node("Objects").map_err(broken)?;
        for (at, model) in models.iter().enumerate() {
            if !step(at as f32 / models.len() as f32) {
                return Err(MeshIoError::Stopped);
            }
            objects(&mut writer, at, model).map_err(broken)?;
        }
        writer.close_node().map_err(broken)?;
        connections(&mut writer, models.len()).map_err(broken)?;
        writer.finalize(&FbxFooter::default()).map_err(broken)?;
        Ok(())
    })
}

/// The id of the object of the kind at `kind` in [`KINDS`] of the model `at`. 0 is the root.
fn id(at: usize, kind: usize) -> i64 {
    (at * KINDS.len() + kind + 1) as i64
}

/// Writes a node with the attributes that `attributes` appends and the children that `children`
/// writes.
fn node<W: Write + Seek>(
    writer: &mut Writer<W>,
    name: &str,
    attributes: impl FnOnce(&mut AttributesWriter<'_, W>) -> Result<()>,
    children: impl FnOnce(&mut Writer<W>) -> Result<()>,
) -> Result<()> {
    attributes(&mut writer.new_node(name)?)?;
    children(writer)?;
    writer.close_node()
}

fn number<W: Write + Seek>(writer: &mut Writer<W>, name: &str, value: i32) -> Result<()> {
    node(writer, name, |a| a.append_i32(value), |_| Ok(()))
}

fn text<W: Write + Seek>(writer: &mut Writer<W>, name: &str, value: &str) -> Result<()> {
    node(writer, name, |a| a.append_string_direct(value), |_| Ok(()))
}

/// Writes one property of a `Properties70` node: its name, types and flags, then its values.
fn property<W: Write + Seek>(
    writer: &mut Writer<W>,
    words: [&str; 4],
    values: impl FnOnce(&mut AttributesWriter<'_, W>) -> Result<()>,
) -> Result<()> {
    node(
        writer,
        "P",
        |a| {
            for word in words {
                a.append_string_direct(word)?;
            }
            values(a)
        },
        |_| Ok(()),
    )
}

/// Writes what comes before the objects: the version, the axes and units, and the object counts.
fn head<W: Write + Seek>(writer: &mut Writer<W>, models: usize) -> Result<()> {
    let none = |_: &mut AttributesWriter<'_, W>| Ok(());
    node(writer, "FBXHeaderExtension", none, |w| {
        number(w, "FBXHeaderVersion", 1003)?;
        number(w, "FBXVersion", 7400)
    })?;
    node(writer, "GlobalSettings", none, |w| {
        number(w, "Version", 1000)?;
        node(w, "Properties70", none, |w| {
            for (name, value) in AXES {
                property(w, [name, "int", "Integer", ""], |a| a.append_i32(value))?;
            }
            for name in ["UnitScaleFactor", "OriginalUnitScaleFactor"] {
                property(w, [name, "double", "Number", ""], |a| a.append_f64(UNIT))?;
            }
            Ok(())
        })
    })?;
    node(writer, "Definitions", none, |w| {
        number(w, "Version", 100)?;
        number(w, "Count", (models * KINDS.len()) as i32)?;
        for kind in KINDS {
            node(
                w,
                "ObjectType",
                |a| a.append_string_direct(kind),
                |w| number(w, "Count", models as i32),
            )?;
        }
        Ok(())
    })
}

/// Writes the mesh, the node and the material of the model `at`.
fn objects<W: Write + Seek>(writer: &mut Writer<W>, at: usize, model: &WriteModel) -> Result<()> {
    let mesh = model.joined();
    // A name in a binary file is followed by two bytes and the object's class.
    let object = |kind: usize, subclass: &'static str| {
        let name = format!("{}\0\u{1}{}", model.name, KINDS[kind]);
        move |a: &mut AttributesWriter<'_, W>| {
            a.append_i64(id(at, kind))?;
            a.append_string_direct(&name)?;
            a.append_string_direct(subclass)
        }
    };
    node(writer, KINDS[0], object(0, "Mesh"), |w| geometry(w, &mesh))?;
    node(writer, KINDS[1], object(1, "Mesh"), |w| {
        number(w, "Version", 232)
    })?;
    node(writer, KINDS[2], object(2, ""), |w| {
        number(w, "Version", 102)?;
        text(w, "ShadingModel", "lambert")?;
        let none = |_: &mut AttributesWriter<'_, W>| Ok(());
        node(w, "Properties70", none, |w| {
            let Some(colour) = model.colour else {
                return Ok(());
            };
            property(w, ["DiffuseColor", "Color", "", "A"], |a| {
                colour
                    .iter()
                    .try_for_each(|&channel| a.append_f64(f64::from(channel) / 255.0))
            })
        })
    })
}

/// Writes the corners and triangles of a mesh, all of the first material of its node.
fn geometry<W: Write + Seek>(writer: &mut Writer<W>, mesh: &Mesh) -> Result<()> {
    let none = |_: &mut AttributesWriter<'_, W>| Ok(());
    let corners = mesh.vertices.iter().flat_map(|v| v.as_dvec3().to_array());
    node(
        writer,
        "Vertices",
        |a| a.append_arr_f64_from_iter(None, corners),
        |_| Ok(()),
    )?;
    // The last index of each polygon is stored as its bitwise complement.
    let indices = mesh
        .faces
        .iter()
        .flat_map(|&[a, b, c]| [a as i32, b as i32, !(c as i32)]);
    node(
        writer,
        "PolygonVertexIndex",
        |a| a.append_arr_i32_from_iter(None, indices),
        |_| Ok(()),
    )?;
    number(writer, "GeometryVersion", 124)?;
    node(
        writer,
        "LayerElementMaterial",
        |a| a.append_i32(0),
        |w| {
            number(w, "Version", 101)?;
            text(w, "Name", "")?;
            text(w, "MappingInformationType", "AllSame")?;
            text(w, "ReferenceInformationType", "IndexToDirect")?;
            node(
                w,
                "Materials",
                |a| a.append_arr_i32_from_iter(None, [0]),
                |_| Ok(()),
            )
        },
    )?;
    node(
        writer,
        "Layer",
        |a| a.append_i32(0),
        |w| {
            number(w, "Version", 100)?;
            node(w, "LayerElement", none, |w| {
                text(w, "Type", "LayerElementMaterial")?;
                number(w, "TypedIndex", 0)
            })
        },
    )
}

/// Writes which mesh and material belong to which node, and that each node stands in the root.
fn connections<W: Write + Seek>(writer: &mut Writer<W>, models: usize) -> Result<()> {
    let none = |_: &mut AttributesWriter<'_, W>| Ok(());
    node(writer, "Connections", none, |w| {
        for at in 0..models {
            for (child, parent) in [
                (id(at, 1), 0),
                (id(at, 0), id(at, 1)),
                (id(at, 2), id(at, 1)),
            ] {
                node(
                    w,
                    "C",
                    |a| {
                        a.append_string_direct("OO")?;
                        a.append_i64(child)?;
                        a.append_i64(parent)
                    },
                    |_| Ok(()),
                )?;
            }
        }
        Ok(())
    })
}
