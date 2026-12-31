// SPDX-License-Identifier: AGPL-3.0-only
//! Model files: which formats there are, what one holds, and the reader and writer of each.

use std::path::Path;
use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;

use crate::error::file_name;
use crate::{IO, MeshIoError, amf, fbx, obj, ply, read_stl, three_mf, write_stl};

#[cfg(test)]
mod tests;

/// How far an element of a matrix may be from a turn about the vertical and still be read as one.
/// Matrices in files are written with about six decimals.
const TURN_TOLERANCE: f64 = 1e-5;

/// A format of a model file, which the file's ending names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Binary or text STL.
    Stl,
    /// Wavefront OBJ.
    Obj,
    /// Stanford PLY.
    Ply,
    /// The 3D Manufacturing Format.
    ThreeMf,
    /// The Additive Manufacturing File Format.
    Amf,
    /// Autodesk FBX.
    Fbx,
}

impl Format {
    /// Every format.
    pub const ALL: [Format; 6] = [
        Format::Stl,
        Format::Obj,
        Format::Ply,
        Format::ThreeMf,
        Format::Amf,
        Format::Fbx,
    ];

    /// The format that the ending of `path` names, in any case.
    pub fn of(path: &Path) -> Option<Format> {
        let ending = path.extension()?.to_str()?;
        Format::ALL.into_iter().find(|format| {
            format
                .extensions()
                .iter()
                .any(|known| ending.eq_ignore_ascii_case(known))
        })
    }

    /// The file endings of the format, without the dot.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Stl => &["stl"],
            Format::Obj => &["obj"],
            Format::Ply => &["ply"],
            Format::ThreeMf => &["3mf"],
            Format::Amf => &["amf"],
            Format::Fbx => &["fbx"],
        }
    }

    /// Whether a file of this format states the unit of its lengths.
    pub fn states_unit(self) -> bool {
        match self {
            Format::Stl | Format::Obj | Format::Ply => false,
            Format::ThreeMf | Format::Amf | Format::Fbx => true,
        }
    }

    /// What of a model a file of this format does not hold, or nothing.
    pub fn not_written(self) -> &'static str {
        match self {
            Format::Stl | Format::Ply => "names and colours",
            Format::Obj => "colours",
            Format::ThreeMf | Format::Amf | Format::Fbx => "",
        }
    }
}

/// One model of a file.
#[derive(Debug)]
pub struct ReadModel {
    /// The name in the file, or the file's name where the file gives none.
    pub name: String,
    /// The one colour of the model, as red, green and blue.
    pub colour: Option<[u8; 3]>,
    /// The triangles in millimetres, at the model's first place in the file.
    pub mesh: Mesh,
    /// The further places of the same model.
    pub copies: Vec<ReadCopy>,
}

/// A further place of a model: its mesh turned about the vertical through the file's origin and
/// then shifted.
#[derive(Clone, Copy, Debug)]
pub struct ReadCopy {
    /// The turn in radians, anticlockwise seen from above.
    pub turn: f64,
    /// The shift in millimetres.
    pub shift: DVec3,
}

/// What a model file holds.
#[derive(Debug)]
pub struct ReadFile {
    /// The models, at least one.
    pub models: Vec<ReadModel>,
    /// What the file holds and the models do not, each kind once.
    pub not_read: Vec<NotRead>,
}

/// A kind of content that reading leaves behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotRead {
    /// Images laid on the surface.
    Textures,
    /// Colours of single corners or triangles.
    VertexColours,
    /// Print settings and paint of other programs.
    OtherSettings,
    /// Supports.
    Supports,
    /// Parts that cut holes into a model, this many of them.
    CuttingParts(usize),
    /// Curved triangles, which are read as flat ones.
    Curves,
    /// Several materials in one model.
    MixedMaterials,
    /// Movement over time.
    Animation,
    /// Bones and the skin on them.
    Bones,
    /// Cameras.
    Cameras,
    /// Lights.
    Lights,
}

impl NotRead {
    /// The content in words, as a plural that can start the sentence "... were not read".
    pub fn text(self) -> &'static str {
        match self {
            NotRead::Textures => "textures",
            NotRead::VertexColours => "vertex colours",
            NotRead::OtherSettings => "settings of other slicers",
            NotRead::Supports => "supports",
            NotRead::CuttingParts(_) => "parts that cut holes",
            NotRead::Curves => "curved triangles",
            NotRead::MixedMaterials => "mixed materials",
            NotRead::Animation => "animations",
            NotRead::Bones => "bones",
            NotRead::Cameras => "cameras",
            NotRead::Lights => "lights",
        }
    }
}

/// One model to write.
pub struct WriteModel {
    /// The name of the model.
    pub name: String,
    /// The one colour of the model, as red, green and blue.
    pub colour: Option<[u8; 3]>,
    /// The meshes that make up the model, each moved by its transform, in millimetres.
    pub parts: Vec<(Arc<Mesh>, DAffine3)>,
}

impl WriteModel {
    /// The corners and triangles of all parts as one mesh. A part under a mirroring transform
    /// has two corners of each triangle swapped, so that the triangle keeps facing outward.
    pub(crate) fn joined(&self) -> Mesh {
        let mut joined = Mesh::default();
        for (mesh, transform) in &self.parts {
            let base = joined.vertices.len() as u32;
            let mirrored = transform.matrix3.determinant() < 0.0;
            joined.vertices.extend(
                mesh.vertices
                    .iter()
                    .map(|corner| transform.transform_point3(corner.as_dvec3()).as_vec3()),
            );
            joined.faces.extend(mesh.faces.iter().map(|&[a, b, c]| {
                let face = if mirrored { [a, c, b] } else { [a, b, c] };
                face.map(|corner| base + corner)
            }));
        }
        joined
    }
}

/// An object of a file and the places the file puts it.
pub(crate) struct Body {
    /// The object's name, empty where the file gives none.
    pub name: String,
    /// The object's one colour.
    pub colour: Option<[u8; 3]>,
    /// The corners in the object's own coordinates.
    pub vertices: Vec<DVec3>,
    /// The triangles, each three indices into `vertices`.
    pub faces: Vec<[u32; 3]>,
    /// The transforms from those coordinates to millimetres.
    pub places: Vec<DAffine3>,
}

impl Body {
    /// Adds the models of this object to `models`. A place that differs from the place of one of
    /// them only by a turn about the vertical and a shift is a copy of it; every other place,
    /// also a mirrored one, is worked into the corners of a model of its own.
    pub(crate) fn place(self, models: &mut Vec<ReadModel>) {
        if self.faces.is_empty() {
            return;
        }
        let first = models.len();
        // The place worked into the mesh of each model from `first` on.
        let mut worked_in: Vec<DAffine3> = Vec::new();
        for &place in &self.places {
            let copy = worked_in.iter().enumerate().find_map(|(at, first_place)| {
                Some((at, turn_and_shift(place * first_place.inverse())?))
            });
            if let Some((at, copy)) = copy {
                models[first + at].copies.push(copy);
                continue;
            }
            let mirrored = place.matrix3.determinant() < 0.0;
            let vertices: Vec<Vec3> = self
                .vertices
                .iter()
                .map(|&corner| place.transform_point3(corner).as_vec3())
                .collect();
            let faces = self
                .faces
                .iter()
                .map(|&[a, b, c]| if mirrored { [a, c, b] } else { [a, b, c] })
                .collect();
            models.push(ReadModel {
                name: self.name.clone(),
                colour: self.colour,
                mesh: Mesh::new(vertices, faces),
                copies: Vec::new(),
            });
            worked_in.push(place);
        }
    }
}

/// `transform` as a turn about the vertical and a shift, if it is no more than that.
fn turn_and_shift(transform: DAffine3) -> Option<ReadCopy> {
    let (x, y, z) = (
        transform.matrix3.x_axis,
        transform.matrix3.y_axis,
        transform.matrix3.z_axis,
    );
    let near = |value: f64| value.abs() <= TURN_TOLERANCE;
    let turned = near(z.x)
        && near(z.y)
        && near(z.z - 1.0)
        && near(x.z)
        && near(y.z)
        && near(x.length_squared() - 1.0)
        && near(y.x + x.y)
        && near(y.y - x.x);
    turned.then(|| ReadCopy {
        turn: x.y.atan2(x.x),
        shift: transform.translation,
    })
}

/// Reads the models of the file at `path`, whose ending names its format. An STL file is one
/// model, and so is a PLY file.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub fn read_models(
    path: &Path,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<ReadFile, MeshIoError> {
    vulcan_prof::scope!(IO, "io.read_models");
    let mut read = match Format::of(path) {
        Some(Format::Stl) => ReadFile {
            models: vec![ReadModel {
                name: String::new(),
                colour: None,
                mesh: read_stl(path, step)?,
                copies: Vec::new(),
            }],
            not_read: Vec::new(),
        },
        Some(Format::ThreeMf) => three_mf::read(path, step)?,
        Some(Format::Amf) => amf::read(path, step)?,
        Some(Format::Obj) => obj::read(path, step)?,
        Some(Format::Ply) => ply::read(path, step)?,
        Some(Format::Fbx) => fbx::read(path, step)?,
        None => {
            return Err(MeshIoError::UnknownFormat {
                file: file_name(path),
            });
        }
    };
    if read.models.is_empty() {
        return Err(MeshIoError::NoTriangles {
            file: file_name(path),
        });
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    for model in read.models.iter_mut().filter(|model| model.name.is_empty()) {
        model.name = stem.clone().into_owned();
    }
    read.not_read.sort_unstable();
    // The counts of parts that cut holes add up to one.
    read.not_read.dedup_by(|next, kept| match (next, kept) {
        (NotRead::CuttingParts(more), NotRead::CuttingParts(count)) => {
            *count += *more;
            true
        }
        (next, kept) => next == kept,
    });
    Ok(read)
}

/// Writes `models` to `path` in the format its ending names, in millimetres. Other endings are
/// refused as of an unknown format. The file is written beside `path` and then renamed to it, so
/// on a failure or a stop `path` is as it was.
///
/// `step` is given the share done, from 0 to 1, and returns false to stop.
pub fn write_models(
    path: &Path,
    models: &[WriteModel],
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), MeshIoError> {
    vulcan_prof::scope!(IO, "io.write_models");
    match Format::of(path) {
        Some(Format::Stl) => {
            let parts: Vec<_> = models
                .iter()
                .flat_map(|model| model.parts.iter().cloned())
                .collect();
            write_stl(path, &parts, step)
        }
        Some(Format::ThreeMf) => three_mf::write(path, models, step),
        Some(Format::Amf) => amf::write(path, models, step),
        Some(Format::Obj) => obj::write(path, models, step),
        Some(Format::Ply) => ply::write(path, models, step),
        Some(Format::Fbx) => fbx::write(path, models, step),
        None => Err(MeshIoError::UnknownFormat {
            file: file_name(path),
        }),
    }
}
