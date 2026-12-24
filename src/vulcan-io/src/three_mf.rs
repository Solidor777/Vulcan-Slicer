// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Reading and writing 3MF packages.
//!
//! Format: the 3MF Core Specification with its Materials and Production extensions,
//! <https://3mf.io/specification/>.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use glam::{DAffine3, DVec3};

use self::model::{Colours, MeshPart, Model, Object, Placed, Shape};
use self::package::{Fault, Package};
use self::settings::ObjectSettings;
use crate::error::file_name;
use crate::models::Body;
use crate::stl::Watched;
use crate::{MeshIoError, NotRead, ReadFile};

mod model;
pub(crate) mod package;
mod parse;
pub(crate) mod settings;
mod write;

pub(crate) use write::write;

/// How deep a chain of components may nest before the file is called malformed. The
/// specification forbids a cycle; nothing in a file stops one.
const MAX_DEPTH: usize = 64;

/// Reads the build of a 3MF package: each object it places, with the places.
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
    let parts = Package::open(&mut watched, len).and_then(|mut package| {
        if package.protected()? {
            return Err(Fault::Protected);
        }
        Parts::read(&mut package)
    });
    if watched.stopped {
        return Err(MeshIoError::Stopped);
    }
    let parts = parts.map_err(|fault| match fault {
        Fault::Protected => MeshIoError::Protected {
            file: file_name(path),
        },
        Fault::Bad(reason) => malformed(path, reason),
    })?;
    parts.build(step).map_err(|error| match error {
        Walk::Stopped => MeshIoError::Stopped,
        Walk::Bad(reason) => malformed(path, reason),
    })
}

fn malformed(path: &Path, reason: String) -> MeshIoError {
    MeshIoError::Malformed {
        file: file_name(path),
        format: "3MF",
        reason,
    }
}

/// Why the walk through a build ended early.
enum Walk {
    Stopped,
    Bad(String),
}

/// The root model part and every part its build and components name. Only the root may
/// name another part, so one level is all there is.
struct Parts {
    root_name: String,
    root: Model,
    others: HashMap<String, Model>,
    /// What other slicers keep about the objects of the root, by their id.
    settings: HashMap<u32, ObjectSettings>,
    /// What the package and its model parts hold that is not read.
    not_read: Vec<NotRead>,
}

/// One object being gathered from its mesh or its components.
#[derive(Default)]
struct Gathered {
    vertices: Vec<DVec3>,
    faces: Vec<[u32; 3]>,
    colour: Option<[u8; 3]>,
    not_read: Vec<NotRead>,
}

impl Parts {
    fn read(package: &mut Package<impl Read + Seek>) -> Result<Self, Fault> {
        let written = package.root_name()?;
        let root = package.model(&written, true)?;
        let root_name = package::part_name(&written);
        let components = root
            .objects
            .values()
            .flat_map(|object| match &object.shape {
                Shape::Components(components) => components.as_slice(),
                _ => &[],
            });
        let mut others = HashMap::new();
        for named in root.build.iter().chain(components) {
            let Some(written) = named.path.as_deref() else {
                continue;
            };
            let at = package::part_name(written);
            if at != root_name && !others.contains_key(&at) {
                let model = package.model(written, false)?;
                others.insert(at, model);
            }
        }
        let mut not_read = package.not_read();
        for model in others.values().chain([&root]) {
            not_read.extend_from_slice(&model.not_read);
        }
        let settings = settings::read(package)?;
        Ok(Self {
            root_name,
            root,
            others,
            settings,
            not_read,
        })
    }

    /// The name and model of the part that a build item or component names, `here` when it
    /// names none.
    fn part<'a>(
        &'a self,
        written: Option<&str>,
        here: (&'a str, &'a Model),
    ) -> Result<(&'a str, &'a Model), Walk> {
        let Some(at) = written.map(package::part_name) else {
            return Ok(here);
        };
        if at == self.root_name {
            return Ok((&self.root_name, &self.root));
        }
        self.others
            .get_key_value(&at)
            .map(|(name, model)| (name.as_str(), model))
            .ok_or_else(|| Walk::Bad(format!("no model part at {at}")))
    }

    /// The models of the build, one object at a time in the order the build first names them.
    fn build(&self, step: &mut dyn FnMut(f32) -> bool) -> Result<ReadFile, Walk> {
        let unit = DAffine3::from_scale(DVec3::splat(self.root.mm_per_unit));
        let root = (self.root_name.as_str(), &self.root);
        let mut placed: Vec<((&str, u32), Vec<DAffine3>)> = Vec::new();
        let mut index = HashMap::new();
        for item in &self.root.build {
            let (part, _) = self.part(item.path.as_deref(), root)?;
            let at = *index.entry((part, item.objectid)).or_insert_with(|| {
                placed.push(((part, item.objectid), Vec::new()));
                placed.len() - 1
            });
            placed[at].1.push(unit * item.transform);
        }

        let mut read = ReadFile {
            models: Vec::new(),
            not_read: self.not_read.clone(),
        };
        for ((part, id), places) in placed {
            if !step(1.0) {
                return Err(Walk::Stopped);
            }
            let here = self.part(Some(part), root)?;
            let mut gathered = Gathered::default();
            let settings = (here.0 == self.root_name)
                .then(|| self.settings.get(&id))
                .flatten();
            self.gather(here, id, DAffine3::IDENTITY, 0, settings, &mut gathered)?;
            read.not_read.append(&mut gathered.not_read);
            let mut name = here.1.objects[&id].name.clone();
            if name.is_empty() {
                name = settings.map_or_else(String::new, |settings| settings.name.clone());
            }
            Body {
                name,
                colour: gathered.colour,
                vertices: gathered.vertices,
                faces: gathered.faces,
                places,
            }
            .place(&mut read.models);
        }
        Ok(read)
    }

    /// Adds one object's triangles to `out`, following components to the meshes below.
    fn gather(
        &self,
        here: (&str, &Model),
        id: u32,
        place: DAffine3,
        depth: usize,
        settings: Option<&ObjectSettings>,
        out: &mut Gathered,
    ) -> Result<(), Walk> {
        if depth > MAX_DEPTH {
            return Err(Walk::Bad(format!(
                "components nest more than {MAX_DEPTH} deep"
            )));
        }
        let object = here
            .1
            .objects
            .get(&id)
            .ok_or_else(|| Walk::Bad(format!("no object with id {id}")))?;
        if object.support {
            out.not_read.push(NotRead::Supports);
            return Ok(());
        }
        // A part is an object below the one the settings are of, which may have a part's id.
        let parts = settings
            .filter(|_| depth > 0)
            .map(|settings| &settings.parts);
        if let Some(&kind) = parts.and_then(|parts| parts.get(&id)) {
            out.not_read.push(kind);
            return Ok(());
        }
        match &object.shape {
            Shape::Mesh(mesh) => {
                // Triangle ranges count in the mesh of the object itself.
                let ranges = settings
                    .filter(|_| depth == 0)
                    .map_or(&[][..], |settings| &settings.ranges);
                push(here.1, object, mesh, place, ranges, out)
            }
            Shape::Components(components) => components.iter().try_for_each(
                |Placed {
                     objectid,
                     transform,
                     path,
                 }| {
                    let below = self.part(path.as_deref(), here)?;
                    let place = place * *transform;
                    self.gather(below, *objectid, place, depth + 1, settings, out)
                },
            ),
            Shape::Unsupported(kind) => {
                Err(Walk::Bad(format!("it uses {kind}, which are not read")))
            }
            Shape::Empty => Ok(()),
        }
    }
}

/// Adds the mesh of one object, moved by `place`, to `out`, without the triangles of the ranges
/// in `left_out` and the vertices only they use.
fn push(
    model: &Model,
    object: &Object,
    mesh: &MeshPart,
    place: DAffine3,
    left_out: &[(u32, u32, NotRead)],
    out: &mut Gathered,
) -> Result<(), Walk> {
    let count = mesh.vertices.len() as u32;
    // A mirroring placement turns every face inside out, so the winding is put back.
    let mirrored = place.matrix3.determinant() < 0.0;
    out.not_read
        .extend(left_out.iter().map(|&(_, _, kind)| kind));
    let solid = |at: usize| {
        !left_out
            .iter()
            .any(|&(first, last, _)| (first..=last).contains(&(at as u32)))
    };
    let solid_triangles = || {
        mesh.triangles
            .iter()
            .enumerate()
            .filter(|&(at, _)| solid(at))
            .map(|(_, triangle)| triangle)
    };
    let mut used = vec![left_out.is_empty(); mesh.vertices.len()];
    if !left_out.is_empty() {
        for index in solid_triangles().flat_map(|triangle| triangle.vertices) {
            if let Some(used) = used.get_mut(index as usize) {
                *used = true;
            }
        }
    }
    // The place in `out` of each vertex that is kept.
    let mut kept = vec![0; mesh.vertices.len()];
    for (at, &vertex) in mesh.vertices.iter().enumerate() {
        if used[at] {
            kept[at] = out.vertices.len() as u32;
            out.vertices.push(place.transform_point3(vertex));
        }
    }
    for triangle in solid_triangles() {
        let [i, j, k] = triangle.vertices;
        if i >= count || j >= count || k >= count {
            return Err(Walk::Bad(format!(
                "a triangle names vertex {} of {count}",
                i.max(j).max(k)
            )));
        }
        let face = if mirrored { [i, k, j] } else { [i, j, k] };
        out.faces.push(face.map(|index| kept[index as usize]));

        let Some((group, colours)) = triangle
            .pid
            .or(object.pid)
            .and_then(|id| Some((id, model.colours.get(&id)?)))
        else {
            continue;
        };
        // Without `p1` the object's `pindex` holds, and without `p2` or `p3`, `p1` does.
        // An object's `pindex` indexes the object's own group only.
        let own = object.pindex.filter(|_| object.pid == Some(group));
        let first = triangle.properties[0].or(own).unwrap_or(0);
        for index in triangle.properties.map(|index| index.unwrap_or(first)) {
            let Some(colour) = colours.at(index) else {
                continue;
            };
            if *out.colour.get_or_insert(colour) != colour {
                out.not_read.push(match colours {
                    Colours::Materials(_) => NotRead::MixedMaterials,
                    Colours::Corners(_) => NotRead::VertexColours,
                });
            }
        }
    }
    Ok(())
}
