// SPDX-License-Identifier: AGPL-3.0-only
//! What PrusaSlicer, OrcaSlicer and Bambu Studio keep about objects beside the model parts:
//! which parts of an object are not solid, and the object's name.
//!
//! Layout as the importers of the programs read it: `Slic3r/Biz/Config/Legacy/3mf_legacy.cpp` and,
//! for the JSON of PrusaSlicer 3, `Slic3r/Biz/Format/3mf/PrusaFile.cpp` of PrusaSlicer, and
//! `libslic3r/Format/bbs_3mf.cpp` of OrcaSlicer.

use std::collections::HashMap;
use std::io::{Read, Seek};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde_json::Value;

use super::package::Package;
use crate::NotRead;

/// PrusaSlicer's file: the parts of an object are ranges of the triangles of its mesh.
const PRUSA: &str = "Metadata/Slic3r_PE_model.config";

/// The file of OrcaSlicer and Bambu Studio: the parts of an object are the mesh objects it is
/// made of.
const ORCA: &str = "Metadata/model_settings.config";

/// PrusaSlicer 3's file: the parts of an object are the components it is made of.
const PRUSA_3: &str = "Metadata/PrusaSlicer3_project.json";

/// The settings of one object of the root model part.
#[derive(Default)]
pub(super) struct ObjectSettings {
    /// The object's name, empty where the file gives none.
    pub name: String,
    /// The first and last triangle of each part of the object's mesh that is not solid.
    pub ranges: Vec<(u32, u32, NotRead)>,
    /// The objects it is made of that are not solid, by their id.
    pub parts: HashMap<u32, NotRead>,
}

/// The settings by the object's id, of whichever of these files the package holds.
pub(super) fn read(
    package: &mut Package<impl Read + Seek>,
) -> Result<HashMap<u32, ObjectSettings>, String> {
    let mut objects = HashMap::new();
    for name in [PRUSA, ORCA] {
        if let Some(bytes) = package.bytes(name)? {
            parse(&bytes, &mut objects).map_err(|reason| format!("{name}: {reason}"))?;
        }
    }
    if let Some(bytes) = package.bytes(PRUSA_3)? {
        parse_json(&bytes, &mut objects).map_err(|reason| format!("{PRUSA_3}: {reason}"))?;
    }
    Ok(objects)
}

fn parse_json(bytes: &[u8], objects: &mut HashMap<u32, ObjectSettings>) -> Result<(), String> {
    let project: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let id = |value: &Value| value["id"].as_u64().and_then(|id| u32::try_from(id).ok());
    for object in list(&project["objects"]) {
        for volume in list(&object["volumes"]) {
            let kind = volume["type"].as_str().and_then(left_out);
            if let (Some(object), Some(part), Some(kind)) = (id(&object), id(&volume), kind) {
                objects.entry(object).or_default().parts.insert(part, kind);
            }
        }
    }
    Ok(())
}

/// The part being read.
#[derive(Default)]
struct Volume {
    /// The mesh object of an OrcaSlicer part.
    part: Option<u32>,
    /// The first and last triangle of a PrusaSlicer part.
    range: Option<(u32, u32)>,
    /// What to report when the part is not solid.
    left_out: Option<NotRead>,
}

/// What to report for a part of the type `kind`, or nothing for a solid one.
pub(crate) fn left_out(kind: &str) -> Option<NotRead> {
    match kind {
        "SupportBlocker" | "SupportEnforcer" | "support_blocker" | "support_enforcer" => {
            Some(NotRead::Supports)
        }
        "ParameterModifier" | "NegativeVolume" | "modifier_part" | "negative_part" => {
            Some(NotRead::OtherSettings)
        }
        _ => None,
    }
}

fn parse(bytes: &[u8], objects: &mut HashMap<u32, ObjectSettings>) -> Result<(), String> {
    let mut reader = Reader::from_reader(bytes);
    let mut buffer = Vec::new();
    let mut object: Option<u32> = None;
    let mut volume: Option<Volume> = None;
    loop {
        let event = reader
            .read_event_into(&mut buffer)
            .map_err(|error| error.to_string())?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(element) | Event::Empty(element) => {
                match element.local_name().as_ref() {
                    "object" => object = number(&element, "id")?,
                    "volume" | "part" => {
                        volume = Some(Volume {
                            part: number(&element, "id")?,
                            range: number(&element, "firstid")?.zip(number(&element, "lastid")?),
                            left_out: attribute(&element, "subtype")?.and_then(|k| left_out(&k)),
                        });
                        if empty {
                            close(objects, object, volume.take());
                        }
                    }
                    "metadata" => {
                        let key = attribute(&element, "key")?.unwrap_or_default();
                        let value = attribute(&element, "value")?.unwrap_or_default();
                        match (&mut volume, key.as_str()) {
                            (Some(volume), "volume_type") => volume.left_out = left_out(&value),
                            // PrusaSlicer before 2.3 marks a modifier this way.
                            (Some(volume), "modifier") if value == "1" => {
                                volume.left_out = Some(NotRead::OtherSettings);
                            }
                            (None, "name") => {
                                if let Some(id) = object {
                                    objects.entry(id).or_default().name = value;
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            Event::End(element) => match element.local_name().as_ref() {
                "object" => object = None,
                "volume" | "part" => close(objects, object, volume.take()),
                _ => {}
            },
            Event::Eof => return Ok(()),
            _ => {}
        }
        buffer.clear();
    }
}

/// Files a part that is not solid under its object.
fn close(objects: &mut HashMap<u32, ObjectSettings>, object: Option<u32>, volume: Option<Volume>) {
    let (Some(id), Some(volume)) = (object, volume) else {
        return;
    };
    let Some(kind) = volume.left_out else {
        return;
    };
    let settings = objects.entry(id).or_default();
    if let Some((first, last)) = volume.range {
        settings.ranges.push((first, last, kind));
    } else if let Some(part) = volume.part {
        settings.parts.insert(part, kind);
    }
}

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

fn number(element: &BytesStart<'_>, name: &str) -> Result<Option<u32>, String> {
    attribute(element, name)?
        .map(|value| {
            value
                .trim()
                .parse()
                .map_err(|_| format!("the {name} {value} is not a number"))
        })
        .transpose()
}
