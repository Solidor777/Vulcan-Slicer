// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! A model part's XML read into a [`Model`] in one streaming pass. Elements of a namespace
//! not read here are skipped, as the core specification asks of a consumer.

use std::io::BufRead;
use std::str::FromStr;

use glam::{DAffine3, DVec3};
use quick_xml::events::attributes::Attribute;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{Namespace, NamespaceResolver, ResolveResult};
use quick_xml::{NsReader, XmlVersion};

use super::model::{Colours, MeshPart, Model, Object, Placed, Shape, Triangle};
use crate::NotRead;

const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const MATERIAL: &str = "http://schemas.microsoft.com/3dmanufacturing/material/2015/02";
const PRODUCTION: &str = "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";

#[derive(Clone, Copy)]
enum Space {
    Core,
    Material,
    Other,
}

impl Space {
    /// A part declaring no namespace at all is read as core, as the files that do so mean it.
    fn of(resolved: &ResolveResult<'_>) -> Self {
        match resolved {
            ResolveResult::Bound(Namespace(CORE)) | ResolveResult::Unbound => Self::Core,
            ResolveResult::Bound(Namespace(MATERIAL)) => Self::Material,
            _ => Self::Other,
        }
    }
}

/// Reads one model part. Only the root part may place an object from another part, so `root`
/// says whether a component's `p:path` is allowed.
pub(super) fn parse(source: impl BufRead, root: bool) -> Result<Model, String> {
    let mut reader = NsReader::from_reader(source);
    let mut parser = Parser {
        model: Model::default(),
        object: None,
        colours: None,
        root,
    };
    let (mut buffer, mut skipped) = (Vec::new(), Vec::new());
    loop {
        let (resolved, event) = reader
            .read_resolved_event_into(&mut buffer)
            .map_err(|error| error.to_string())?;
        let space = Space::of(&resolved);
        match event {
            Event::Start(element) if matches!(space, Space::Other) => {
                parser.open(space, &element, reader.resolver())?;
                reader
                    .read_to_end_into(element.name(), &mut skipped)
                    .map_err(|error| error.to_string())?;
                skipped.clear();
            }
            Event::Start(element) => parser.open(space, &element, reader.resolver())?,
            Event::Empty(element) => {
                parser.open(space, &element, reader.resolver())?;
                parser.close(space, element.local_name().as_ref());
            }
            Event::End(element) => parser.close(space, element.local_name().as_ref()),
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    Ok(parser.model)
}

/// The model so far, and the object or colour group whose children are being read.
struct Parser {
    model: Model,
    object: Option<(u32, Object)>,
    colours: Option<(u32, Colours)>,
    root: bool,
}

impl Parser {
    fn open(
        &mut self,
        space: Space,
        element: &BytesStart<'_>,
        names: &NamespaceResolver,
    ) -> Result<(), String> {
        match (space, element.local_name().as_ref()) {
            (Space::Core, "model") => self.model.mm_per_unit = mm_per_unit(element)?,
            (Space::Core, "object") => self.object = Some(object(element)?),
            (Space::Core, "mesh") => self.shape(Shape::Mesh(MeshPart::default())),
            (Space::Core, "components") => self.shape(Shape::Components(Vec::new())),
            (Space::Core, "vertex") => {
                if let Some(mesh) = self.mesh() {
                    mesh.vertices.push(vertex(element)?);
                }
            }
            (Space::Core, "triangle") => {
                self.painted(element)?;
                if let Some(mesh) = self.mesh() {
                    mesh.triangles.push(triangle(element)?);
                }
            }
            (Space::Core, "component") => self.component(placed(element, names, "component")?)?,
            (Space::Core, "item") => self.model.build.push(placed(element, names, "item")?),
            (Space::Core, "basematerials") => {
                self.colours = Some((
                    id(element, "basematerials")?,
                    Colours::Materials(Vec::new()),
                ));
            }
            (Space::Material, "colorgroup") => {
                self.colours = Some((id(element, "colorgroup")?, Colours::Corners(Vec::new())));
            }
            (Space::Core, "base") => self.entry(element, "displaycolor")?,
            (Space::Material, "color") => self.entry(element, "color")?,
            (Space::Material, "texture2d") => self.model.not_read.push(NotRead::Textures),
            (Space::Material, "compositematerials" | "multiproperties") => {
                self.model.not_read.push(NotRead::MixedMaterials);
            }
            (Space::Other, "booleanshape") => self.shape(Shape::Unsupported("3MF boolean shapes")),
            (Space::Other, "displacementmesh") => {
                self.shape(Shape::Unsupported("3MF displacement meshes"));
            }
            _ => {}
        }
        Ok(())
    }

    /// Files the closed resource; of two sharing an id, the first is kept.
    fn close(&mut self, space: Space, local: &str) {
        match (space, local) {
            (Space::Core, "object") => {
                if let Some((id, object)) = self.object.take() {
                    self.model.objects.entry(id).or_insert(object);
                }
            }
            (Space::Core, "basematerials") | (Space::Material, "colorgroup") => {
                if let Some((id, colours)) = self.colours.take() {
                    self.model.colours.entry(id).or_insert(colours);
                }
            }
            _ => {}
        }
    }

    /// Adds the colour in the attribute `name` to the open colour group.
    fn entry(&mut self, element: &BytesStart<'_>, name: &str) -> Result<(), String> {
        if let Some((_, colours)) = &mut self.colours {
            let attribute = element
                .try_get_attribute(name)
                .map_err(|error| error.to_string())?;
            colours.push(attribute.and_then(|attribute| colour(&attribute.value)));
        }
        Ok(())
    }

    /// Notes the paint that PrusaSlicer, OrcaSlicer and Bambu Studio put on triangles.
    fn painted(&mut self, element: &BytesStart<'_>) -> Result<(), String> {
        for attribute in attributes(element) {
            let kind = match attribute?.key.as_ref() {
                "paint_supports" | "slic3rpe:custom_supports" => NotRead::Supports,
                "paint_color"
                | "paint_seam"
                | "slic3rpe:mmu_segmentation"
                | "slic3rpe:custom_seam" => NotRead::OtherSettings,
                _ => continue,
            };
            // A part paints many triangles; each kind is noted once.
            if !self.model.not_read.contains(&kind) {
                self.model.not_read.push(kind);
            }
        }
        Ok(())
    }

    /// Gives the open object its shape, unless it already has one.
    fn shape(&mut self, shape: Shape) {
        if let Some((_, object)) = &mut self.object
            && matches!(object.shape, Shape::Empty)
        {
            object.shape = shape;
        }
    }

    fn mesh(&mut self) -> Option<&mut MeshPart> {
        match &mut self.object.as_mut()?.1.shape {
            Shape::Mesh(mesh) => Some(mesh),
            _ => None,
        }
    }

    fn component(&mut self, component: Placed) -> Result<(), String> {
        if !self.root && component.path.is_some() {
            return Err("a component outside the root model names another part".to_owned());
        }
        if let Some((_, object)) = &mut self.object
            && let Shape::Components(components) = &mut object.shape
        {
            components.push(component);
        }
        Ok(())
    }
}

fn mm_per_unit(element: &BytesStart<'_>) -> Result<f64, String> {
    let Some(unit) = element
        .try_get_attribute("unit")
        .map_err(|error| error.to_string())?
    else {
        return Ok(1.0);
    };
    match unit.value.as_ref() {
        "micron" => Ok(0.001),
        "millimeter" => Ok(1.0),
        "centimeter" => Ok(10.0),
        "inch" => Ok(25.4),
        "foot" => Ok(304.8),
        "meter" => Ok(1000.0),
        other => Err(format!("the unit {other}")),
    }
}

fn object(element: &BytesStart<'_>) -> Result<(u32, Object), String> {
    let (mut id, mut object) = (None, Object::default());
    for attribute in attributes(element) {
        let attribute = attribute?;
        match attribute.key.as_ref() {
            "id" => id = Some(number(&attribute, "object")?),
            "name" => object.name = text(&attribute)?,
            "type" => {
                object.support = matches!(attribute.value.as_ref(), "support" | "solidsupport");
            }
            "pid" => object.pid = Some(number(&attribute, "object")?),
            "pindex" => object.pindex = Some(number(&attribute, "object")?),
            _ => {}
        }
    }
    Ok((required(id, "object", "id")?, object))
}

/// The `id` of a resource.
fn id(element: &BytesStart<'_>, of: &str) -> Result<u32, String> {
    for attribute in attributes(element) {
        let attribute = attribute?;
        if attribute.key.as_ref() == "id" {
            return number(&attribute, of);
        }
    }
    Err(format!("a {of} without id"))
}

/// A colour written as `#RRGGBB` or `#RRGGBBAA`, without its transparency.
fn colour(value: &str) -> Option<[u8; 3]> {
    let digits = value.trim().strip_prefix('#')?;
    let channel = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

fn vertex(element: &BytesStart<'_>) -> Result<DVec3, String> {
    let mut at = [None; 3];
    for attribute in attributes(element) {
        let attribute = attribute?;
        let axis = match attribute.key.as_ref() {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            _ => continue,
        };
        at[axis] = Some(finite(&attribute, "vertex")?);
    }
    Ok(DVec3::new(
        required(at[0], "vertex", "x")?,
        required(at[1], "vertex", "y")?,
        required(at[2], "vertex", "z")?,
    ))
}

fn triangle(element: &BytesStart<'_>) -> Result<Triangle, String> {
    let (mut vertices, mut properties, mut pid) = ([None; 3], [None; 3], None);
    for attribute in attributes(element) {
        let attribute = attribute?;
        let slot = match attribute.key.as_ref() {
            "v1" => &mut vertices[0],
            "v2" => &mut vertices[1],
            "v3" => &mut vertices[2],
            "p1" => &mut properties[0],
            "p2" => &mut properties[1],
            "p3" => &mut properties[2],
            "pid" => &mut pid,
            _ => continue,
        };
        *slot = Some(number(&attribute, "triangle")?);
    }
    Ok(Triangle {
        vertices: [
            required(vertices[0], "triangle", "v1")?,
            required(vertices[1], "triangle", "v2")?,
            required(vertices[2], "triangle", "v3")?,
        ],
        pid,
        properties,
    })
}

/// A build item or component. Its `p:path` is the production extension's attribute.
fn placed(element: &BytesStart<'_>, names: &NamespaceResolver, of: &str) -> Result<Placed, String> {
    let (mut objectid, mut transform, mut path) = (None, DAffine3::IDENTITY, None);
    for attribute in attributes(element) {
        let attribute = attribute?;
        match names.resolve_attribute(attribute.key) {
            (ResolveResult::Unbound, local) if local.as_ref() == "objectid" => {
                objectid = Some(number(&attribute, of)?);
            }
            (ResolveResult::Unbound, local) if local.as_ref() == "transform" => {
                transform = matrix(&attribute.value)?;
            }
            (ResolveResult::Bound(Namespace(PRODUCTION)), local) if local.as_ref() == "path" => {
                path = Some(text(&attribute)?);
            }
            _ => {}
        }
    }
    Ok(Placed {
        objectid: required(objectid, of, "objectid")?,
        transform,
        path,
    })
}

/// Twelve numbers placing a row vector: `m00 m01 m02 m10 … m32`, so its rows are glam's columns.
fn matrix(value: &str) -> Result<DAffine3, String> {
    let refused = || format!("the transform {value}");
    let numbers: Vec<f64> = value
        .split_ascii_whitespace()
        .map(|word| word.parse().ok().filter(|number: &f64| number.is_finite()))
        .collect::<Option<_>>()
        .ok_or_else(refused)?;
    let numbers = <[f64; 12]>::try_from(numbers).map_err(|_| refused())?;
    Ok(DAffine3::from_cols_array(&numbers))
}

/// Attributes unchecked for repeats: a vertex or triangle is read millions of times, and a
/// repeated one only means the last of them wins.
fn attributes<'a>(
    element: &'a BytesStart<'a>,
) -> impl Iterator<Item = Result<Attribute<'a>, String>> {
    let mut all = element.attributes();
    all.with_checks(false);
    all.map(|attribute| attribute.map_err(|error| error.to_string()))
}

fn number<T: FromStr>(attribute: &Attribute<'_>, of: &str) -> Result<T, String> {
    attribute.value.trim().parse().map_err(|_| {
        format!(
            "the {of} {} {} is not a number",
            attribute.key.as_ref(),
            attribute.value
        )
    })
}

fn finite(attribute: &Attribute<'_>, of: &str) -> Result<f64, String> {
    let value: f64 = number(attribute, of)?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("the {of} {} is {value}", attribute.key.as_ref()))
    }
}

fn text(attribute: &Attribute<'_>) -> Result<String, String> {
    attribute
        .normalized_value(XmlVersion::Implicit1_0)
        .map(std::borrow::Cow::into_owned)
        .map_err(|error| error.to_string())
}

fn required<T>(value: Option<T>, of: &str, name: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("a {of} without {name}"))
}
