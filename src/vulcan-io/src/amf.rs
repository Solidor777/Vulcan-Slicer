// SPDX-License-Identifier: AGPL-3.0-only
//! Reading and writing AMF files, plain or zipped.
//!
//! Format: ISO/ASTM 52915, the Additive Manufacturing File Format. The reader and the writer are
//! translated from the AMF code of OrcaSlicer, <https://github.com/SoftFever/OrcaSlicer>, which
//! reads the files that Slic3r and PrusaSlicer write as well as those of the standard.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::path::Path;

use glam::{DAffine3, DMat3, DVec3};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::error::file_name;
use crate::models::Body;
use crate::stl::Watched;
use crate::three_mf::package::{Fault, Package};
use crate::three_mf::settings::left_out;
use crate::{MeshIoError, NotRead, ReadFile, WriteModel, write_beside};

/// Vertices or triangles written between two calls of `step`.
const STEP_ELEMENTS: usize = 4096;

/// Why reading ended early.
enum Stop {
    /// The text ends inside an element.
    Short,
    /// The archive has encrypted entries.
    Protected,
    Bad(String),
}

impl From<String> for Stop {
    fn from(reason: String) -> Self {
        Stop::Bad(reason)
    }
}

/// Reads an AMF file, or the first `.amf` entry of a zip archive; the first two bytes tell which.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub(crate) fn read(
    path: &Path,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<ReadFile, MeshIoError> {
    let failed = |error| MeshIoError::io(path, &error);
    let mut file = File::open(path).map_err(failed)?;
    let len = file.metadata().map_err(failed)?.len();
    let mut start = Vec::new();
    (&mut file)
        .take(2)
        .read_to_end(&mut start)
        .map_err(failed)?;
    file.rewind().map_err(failed)?;
    let mut watched = Watched::new(file, len, step);
    let document = if start == b"PK" {
        zipped(&mut watched, len)
    } else {
        parse(BufReader::new(&mut watched))
    };
    if watched.stopped {
        return Err(MeshIoError::Stopped);
    }
    let file = || file_name(path);
    let malformed = |reason| MeshIoError::Malformed {
        file: file(),
        format: "AMF",
        reason,
    };
    document
        .and_then(|document| Ok(document.assemble()?))
        .map_err(|stop| match stop {
            Stop::Short => MeshIoError::TooShort { file: file() },
            Stop::Protected => MeshIoError::Protected { file: file() },
            Stop::Bad(reason) => malformed(reason),
        })
}

fn zipped(source: &mut Watched<'_>, len: u64) -> Result<Document, Stop> {
    let mut package = Package::open(source, len).map_err(|fault| match fault {
        Fault::Protected => Stop::Protected,
        Fault::Bad(reason) => Stop::Bad(reason),
    })?;
    let name = package
        .ending(".amf")
        .ok_or_else(|| "the archive holds no .amf file".to_owned())?;
    let entry = package.entry(&name)?;
    parse(BufReader::new(entry))
}

/// An element the reader knows, by its name and the element around it.
#[derive(Clone, Copy, PartialEq)]
enum Node {
    Amf,
    Metadata,
    Material,
    Object,
    Mesh,
    Vertices,
    Vertex,
    Coordinates,
    /// `x`, `y` or `z`.
    Coordinate(usize),
    Volume,
    Triangle,
    /// `v1`, `v2` or `v3`.
    Corner(usize),
    Color,
    /// `r`, `g` or `b`.
    Channel(usize),
    Constellation,
    Instance,
    /// `deltax`, `deltay` or `deltaz`.
    Delta(usize),
    /// `rx`, `ry` or `rz`.
    Turn(usize),
    Scale,
    ScaleAxis(usize),
    MirrorAxis(usize),
    Unknown,
}

fn node(parent: Option<Node>, name: &str) -> Node {
    let axis = |prefix: &str| {
        ["x", "y", "z"]
            .iter()
            .position(|axis| name.strip_prefix(prefix) == Some(axis))
    };
    match (parent, name) {
        (None, "amf") => Node::Amf,
        (Some(Node::Amf | Node::Material | Node::Object | Node::Volume), "metadata") => {
            Node::Metadata
        }
        (Some(Node::Amf), "material") => Node::Material,
        (Some(Node::Amf), "object") => Node::Object,
        (Some(Node::Amf), "constellation") => Node::Constellation,
        (Some(Node::Object), "mesh") => Node::Mesh,
        (Some(Node::Mesh), "vertices") => Node::Vertices,
        (Some(Node::Mesh), "volume") => Node::Volume,
        (Some(Node::Vertices), "vertex") => Node::Vertex,
        (Some(Node::Vertex), "coordinates") => Node::Coordinates,
        (Some(Node::Coordinates), _) => axis("").map_or(Node::Unknown, Node::Coordinate),
        (Some(Node::Volume), "triangle") => Node::Triangle,
        (Some(Node::Triangle), "v1") => Node::Corner(0),
        (Some(Node::Triangle), "v2") => Node::Corner(1),
        (Some(Node::Triangle), "v3") => Node::Corner(2),
        (
            Some(Node::Object | Node::Volume | Node::Material | Node::Vertex | Node::Triangle),
            "color",
        ) => Node::Color,
        (Some(Node::Color), "r") => Node::Channel(0),
        (Some(Node::Color), "g") => Node::Channel(1),
        (Some(Node::Color), "b") => Node::Channel(2),
        (Some(Node::Constellation), "instance") => Node::Instance,
        (Some(Node::Instance), "scale") => Node::Scale,
        (Some(Node::Instance), _) => None
            .or_else(|| axis("delta").map(Node::Delta))
            .or_else(|| axis("r").map(Node::Turn))
            .or_else(|| axis("scale").map(Node::ScaleAxis))
            .or_else(|| axis("mirror").map(Node::MirrorAxis))
            .unwrap_or(Node::Unknown),
        _ => Node::Unknown,
    }
}

/// A part of an object's mesh.
#[derive(Default)]
struct Volume {
    material: Option<String>,
    colour: Option<[u8; 3]>,
    /// What to report when the volume is not solid.
    left_out: Option<NotRead>,
}

#[derive(Default)]
struct Object {
    id: String,
    name: String,
    colour: Option<[u8; 3]>,
    vertices: Vec<DVec3>,
    faces: Vec<[u32; 3]>,
    volumes: Vec<Volume>,
}

/// One place of an object in a constellation.
struct Instance {
    object: String,
    delta: DVec3,
    /// The turns about the x, y and z axes, in the file's unit of angle.
    turn: DVec3,
    scale: DVec3,
    mirror: DVec3,
}

/// What a file says, before the instances are applied.
struct Document {
    mm_per_unit: f64,
    /// Whether turns are in radians. The standard has degrees; Slic3r and PrusaSlicer, which
    /// name themselves in the `cad` metadata, write radians.
    radians: bool,
    objects: Vec<Object>,
    materials: HashMap<String, Option<[u8; 3]>>,
    instances: Vec<Instance>,
    not_read: Vec<NotRead>,
}

/// The elements open now and the values read inside them.
struct Parser {
    document: Document,
    path: Vec<Node>,
    /// The text of the element read last.
    text: String,
    /// The `type` of the open metadata.
    metadata: String,
    /// The id of the open material.
    material: String,
    point: [Option<f64>; 3],
    corners: [Option<u32>; 3],
    channels: [Option<f64>; 3],
}

fn parse(source: impl BufRead) -> Result<Document, Stop> {
    let mut reader = Reader::from_reader(source);
    let mut parser = Parser {
        document: Document {
            mm_per_unit: 1.0,
            radians: false,
            objects: Vec::new(),
            materials: HashMap::new(),
            instances: Vec::new(),
            not_read: Vec::new(),
        },
        path: Vec::new(),
        text: String::new(),
        metadata: String::new(),
        material: String::new(),
        point: [None; 3],
        corners: [None; 3],
        channels: [None; 3],
    };
    let mut buffer = Vec::new();
    let mut rooted = false;
    loop {
        match reader
            .read_event_into(&mut buffer)
            .map_err(|error| error.to_string())?
        {
            Event::Start(element) => {
                rooted = true;
                parser.open(&element)?;
            }
            Event::Empty(element) => {
                rooted = true;
                parser.open(&element)?;
                parser.close()?;
            }
            Event::End(_) => parser.close()?,
            Event::Text(text) => parser.text.push_str(&text.xml10_content()),
            Event::CData(text) => parser.text.push_str(&text.xml10_content()),
            Event::GeneralRef(reference) => {
                let character = reference
                    .resolve_char_ref()
                    .map_err(|error| error.to_string())?;
                match character {
                    Some(character) => parser.text.push(character),
                    None => parser.text.push_str(
                        quick_xml::escape::resolve_predefined_entity(&reference)
                            .ok_or_else(|| format!("the entity {}", &*reference))?,
                    ),
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    if !rooted || !parser.path.is_empty() {
        return Err(Stop::Short);
    }
    Ok(parser.document)
}

impl Parser {
    fn open(&mut self, element: &BytesStart<'_>) -> Result<(), String> {
        let name = element.local_name();
        let name = name.as_ref();
        let node = node(self.path.last().copied(), name);
        if self.path.is_empty() && node != Node::Amf {
            return Err("it does not start with an amf element".to_owned());
        }
        self.text.clear();
        let document = &mut self.document;
        match node {
            Node::Amf => document.mm_per_unit = mm_per_unit(attribute(element, "unit")?)?,
            Node::Metadata => {
                self.metadata = attribute(element, "type")?.unwrap_or_default();
                if self.metadata == "slic3r.sla_support_points" {
                    document.not_read.push(NotRead::Supports);
                } else if self.metadata.starts_with("slic3r.") {
                    document.not_read.push(NotRead::OtherSettings);
                }
            }
            Node::Material => {
                self.material = attribute(element, "id")?.unwrap_or_default();
                document.materials.insert(self.material.clone(), None);
            }
            Node::Object => document.objects.push(Object {
                id: attribute(element, "id")?.ok_or("an object without id")?,
                ..Object::default()
            }),
            Node::Volume => {
                let material = attribute(element, "materialid")?;
                if let Some(object) = document.objects.last_mut() {
                    object.volumes.push(Volume {
                        material,
                        ..Volume::default()
                    });
                }
            }
            Node::Vertex => self.point = [None; 3],
            Node::Triangle => self.corners = [None; 3],
            Node::Color => self.channels = [None; 3],
            Node::Instance => document.instances.push(Instance {
                object: attribute(element, "objectid")?.ok_or("an instance without objectid")?,
                delta: DVec3::ZERO,
                turn: DVec3::ZERO,
                scale: DVec3::ONE,
                mirror: DVec3::ONE,
            }),
            Node::Unknown => match name {
                "edge" | "normal" => document.not_read.push(NotRead::Curves),
                "texture" | "texmap" | "map" => document.not_read.push(NotRead::Textures),
                "composite" => document.not_read.push(NotRead::MixedMaterials),
                _ => {}
            },
            _ => {}
        }
        self.path.push(node);
        Ok(())
    }

    /// Takes in the element that ends.
    fn close(&mut self) -> Result<(), String> {
        let Some(node) = self.path.pop() else {
            return Ok(());
        };
        let parent = self.path.last().copied();
        match node {
            Node::Coordinate(axis) => self.point[axis] = Some(self.number()?),
            Node::Corner(corner) => {
                let text = self.text.trim();
                let index = text
                    .parse()
                    .map_err(|_| format!("the vertex number {text}"))?;
                self.corners[corner] = Some(index);
            }
            // A colour may be a formula over the position, which is not one colour.
            Node::Channel(channel) => self.channels[channel] = self.text.trim().parse().ok(),
            Node::Color => self.colour(parent),
            Node::Vertex => {
                let [Some(x), Some(y), Some(z)] = self.point else {
                    return Err("a vertex without three coordinates".to_owned());
                };
                if let Some(object) = self.document.objects.last_mut() {
                    object.vertices.push(DVec3::new(x, y, z));
                }
            }
            Node::Triangle => {
                let [Some(a), Some(b), Some(c)] = self.corners else {
                    return Err("a triangle without three vertices".to_owned());
                };
                if let Some(object) = self.document.objects.last_mut()
                    && object.volumes.last().is_none_or(|v| v.left_out.is_none())
                {
                    object.faces.push([a, b, c]);
                }
            }
            Node::Metadata => {
                if parent == Some(Node::Volume) {
                    self.volume_metadata();
                } else if self.metadata == "name" && parent == Some(Node::Object) {
                    if let Some(object) = self.document.objects.last_mut() {
                        object.name = self.text.trim().to_owned();
                    }
                } else if self.metadata == "cad" && parent == Some(Node::Amf) {
                    let cad = self.text.trim();
                    self.document.radians =
                        cad.starts_with("Slic3r") || cad.starts_with("PrusaSlicer");
                }
            }
            Node::Delta(_)
            | Node::Turn(_)
            | Node::Scale
            | Node::ScaleAxis(_)
            | Node::MirrorAxis(_) => {
                let value = self.number()?;
                if let Some(instance) = self.document.instances.last_mut() {
                    match node {
                        Node::Delta(axis) => instance.delta[axis] = value,
                        Node::Turn(axis) => instance.turn[axis] = value,
                        Node::ScaleAxis(axis) => instance.scale[axis] = value,
                        Node::MirrorAxis(axis) => instance.mirror[axis] = value,
                        _ => instance.scale = DVec3::splat(value),
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Marks the open volume as not solid when the metadata just read says so, as Slic3r,
    /// PrusaSlicer and OrcaSlicer write it.
    fn volume_metadata(&mut self) {
        let value = self.text.trim();
        let kind = match self.metadata.as_str() {
            "slic3r.volume_type" => left_out(value),
            // Older files mark a modifier only this way, ahead of any volume type.
            "slic3r.modifier" if value == "1" => Some(NotRead::OtherSettings),
            _ => return,
        };
        let object = self.document.objects.last_mut();
        if let Some(volume) = object.and_then(|object| object.volumes.last_mut()) {
            volume.left_out = kind;
        }
    }

    /// Gives the colour just read to what it is inside of.
    fn colour(&mut self, parent: Option<Node>) {
        let document = &mut self.document;
        if matches!(parent, Some(Node::Vertex | Node::Triangle)) {
            document.not_read.push(NotRead::VertexColours);
            return;
        }
        let [Some(r), Some(g), Some(b)] = self.channels else {
            document.not_read.push(NotRead::VertexColours);
            return;
        };
        // A channel runs from 0 to 1; the conversion holds it to a byte.
        let colour = Some([r, g, b].map(|channel| (channel * 255.0).round() as u8));
        let object = document.objects.last_mut();
        match (parent, object) {
            (Some(Node::Object), Some(object)) => object.colour = colour,
            (Some(Node::Volume), Some(object)) => {
                if let Some(volume) = object.volumes.last_mut() {
                    volume.colour = colour;
                }
            }
            (Some(Node::Material), _) => {
                document.materials.insert(self.material.clone(), colour);
            }
            _ => {}
        }
    }

    fn number(&self) -> Result<f64, String> {
        let text = self.text.trim();
        text.parse()
            .ok()
            .filter(|number: &f64| number.is_finite())
            .ok_or_else(|| format!("the number {text}"))
    }
}

/// The value of the attribute `name` of `element`.
fn attribute(element: &BytesStart<'_>, name: &str) -> Result<Option<String>, String> {
    element
        .try_get_attribute(name)
        .map_err(|error| error.to_string())?
        .map(|attribute| {
            attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map(std::borrow::Cow::into_owned)
                .map_err(|error| error.to_string())
        })
        .transpose()
}

fn mm_per_unit(unit: Option<String>) -> Result<f64, String> {
    match unit.as_deref() {
        None | Some("millimeter") => Ok(1.0),
        Some("inch") => Ok(25.4),
        Some("feet") => Ok(304.8),
        Some("meter") => Ok(1000.0),
        Some("micron") => Ok(0.001),
        Some(other) => Err(format!("the unit {other}")),
    }
}

impl Document {
    /// The models of the file. An object stands where each of its instances puts it, or where
    /// its corners are when no instance names it. An instance naming no object is passed over.
    fn assemble(self) -> Result<ReadFile, String> {
        let unit = DAffine3::from_scale(DVec3::splat(self.mm_per_unit));
        let mut places: HashMap<&str, Vec<DAffine3>> = HashMap::new();
        for instance in &self.instances {
            let turn = if self.radians {
                instance.turn
            } else {
                instance.turn * std::f64::consts::PI / 180.0
            };
            // Scaled and mirrored, then turned about x, y and z in this order, then shifted.
            let turned = DMat3::from_rotation_z(turn.z)
                * DMat3::from_rotation_y(turn.y)
                * DMat3::from_rotation_x(turn.x);
            let linear = turned * DMat3::from_diagonal(instance.scale * instance.mirror);
            places
                .entry(&instance.object)
                .or_default()
                .push(unit * DAffine3::from_mat3_translation(linear, instance.delta));
        }

        let mut read = ReadFile {
            models: Vec::new(),
            not_read: self.not_read,
        };
        for mut object in self.objects {
            let left = object.volumes.iter().filter_map(|volume| volume.left_out);
            let filtered = read.not_read.len();
            read.not_read.extend(left);
            let filtered = read.not_read.len() > filtered;
            let count = object.vertices.len();
            if let Some(&index) = object
                .faces
                .iter()
                .flatten()
                .find(|&&index| index as usize >= count)
            {
                return Err(format!("a triangle names vertex {index} of {count}"));
            }
            if filtered {
                drop_unused(&mut object.vertices, &mut object.faces);
            }
            let solid = object.volumes.iter().filter(|v| v.left_out.is_none());
            let mut colours = solid.filter_map(|volume| {
                let material = || *self.materials.get(volume.material.as_ref()?)?;
                volume.colour.or_else(material)
            });
            let first = colours.next();
            if colours.any(|other| Some(other) != first) {
                read.not_read.push(NotRead::MixedMaterials);
            }
            Body {
                name: object.name,
                colour: object.colour.or(first),
                vertices: object.vertices,
                faces: object.faces,
                places: places
                    .remove(object.id.as_str())
                    .unwrap_or_else(|| vec![unit]),
            }
            .place(&mut read.models);
        }
        Ok(read)
    }
}

/// Removes the corners that no triangle names; every index is one of `vertices`.
fn drop_unused(vertices: &mut Vec<DVec3>, faces: &mut [[u32; 3]]) {
    let mut used = vec![false; vertices.len()];
    for &index in faces.iter().flatten() {
        used[index as usize] = true;
    }
    // The new index of each corner that stays.
    let mut kept = vec![0; vertices.len()];
    let mut next = 0;
    for (at, &used) in used.iter().enumerate() {
        if used {
            vertices[next] = vertices[at];
            kept[at] = next as u32;
            next += 1;
        }
    }
    vertices.truncate(next);
    for index in faces.iter_mut().flatten() {
        *index = kept[*index as usize];
    }
}

/// Writes `models` to `path` as plain AMF in millimetres, each as one object, its parts'
/// transforms worked into the corners.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub(crate) fn write(
    path: &Path,
    models: &[WriteModel],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), MeshIoError> {
    let failed = |error: io::Error| MeshIoError::io(path, &error);
    let elements: usize = (models.iter().flat_map(|model| &model.parts))
        .map(|(mesh, _)| mesh.vertices.len() + mesh.faces.len())
        .sum();
    write_beside(path, failed, |out| {
        let mut done = 0;
        let mut progress = || {
            let go = done % STEP_ELEMENTS != 0 || step(done as f32 / elements as f32);
            done += 1;
            go.then_some(()).ok_or(MeshIoError::Stopped)
        };
        writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#).map_err(failed)?;
        writeln!(out, r#"<amf unit="millimeter">"#).map_err(failed)?;
        writeln!(
            out,
            r#"<metadata type="cad">Vulcan Slicer {}</metadata>"#,
            env!("CARGO_PKG_VERSION")
        )
        .map_err(failed)?;
        for (id, model) in models.iter().enumerate() {
            let mesh = model.joined();
            let name = quick_xml::escape::escape(model.name.as_str());
            writeln!(out, r#"<object id="{}">"#, id + 1).map_err(failed)?;
            writeln!(out, r#"<metadata type="name">{name}</metadata>"#).map_err(failed)?;
            if let Some(colour) = model.colour {
                let [r, g, b] = colour.map(|channel| f64::from(channel) / 255.0);
                writeln!(out, "<color><r>{r}</r><g>{g}</g><b>{b}</b></color>").map_err(failed)?;
            }
            writeln!(out, "<mesh>\n<vertices>").map_err(failed)?;
            for vertex in &mesh.vertices {
                progress()?;
                writeln!(
                    out,
                    "<vertex><coordinates><x>{}</x><y>{}</y><z>{}</z></coordinates></vertex>",
                    vertex.x, vertex.y, vertex.z
                )
                .map_err(failed)?;
            }
            writeln!(out, "</vertices>\n<volume>").map_err(failed)?;
            for [a, b, c] in &mesh.faces {
                progress()?;
                writeln!(
                    out,
                    "<triangle><v1>{a}</v1><v2>{b}</v2><v3>{c}</v3></triangle>"
                )
                .map_err(failed)?;
            }
            writeln!(out, "</volume>\n</mesh>\n</object>").map_err(failed)?;
        }
        writeln!(out, "</amf>").map_err(failed)
    })
}
