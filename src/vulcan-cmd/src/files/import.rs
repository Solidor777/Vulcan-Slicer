// SPDX-License-Identifier: AGPL-3.0-only
//! Reading model files into the project: the import of files and the replacing of the file of an
//! Import step.
//!
//! The work of a job holds the meshes it reads, and its finish hands them to the mesh store, so a
//! job that is cancelled leaves none behind.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_geom::{Box3, Mesh, MeshHash, placed_bounds, weld};
use vulcan_graph::built_in_name as name;
use vulcan_graph::copies::{self, CopySpot};
use vulcan_graph::scene::{GROUP, IMPORT, MODEL, PLACE, PLATE};
use vulcan_graph::{ParamValues, Value};
use vulcan_io::{MeshIoError, MeshStore, NotRead, ReadCopy, ReadFile, read_models};
use vulcan_task::{Queue, TaskContext};

use super::{failure, file_name, kind, path, refusal, watch};
use crate::{CommandContext, CommandError, JobFinish, JobKind, JobStart, JobWork, Selection};

/// The space between the contents of two files of an import, in millimetres.
const GAP_MM: f64 = 5.0;

/// The most characters a name of a model or group has.
const NAME_CHARS: usize = 255;

/// A mesh read from a file, with its equal corners joined.
struct HeldMesh {
    mesh: Arc<Mesh>,
    hash: MeshHash,
    bounds: Box3,
    left_out: usize,
}

impl HeldMesh {
    /// The mesh of `soup`, or `None` when no triangle of it can be used.
    fn join(soup: &Mesh, task: &TaskContext) -> Result<Option<HeldMesh>, CommandError> {
        let joined =
            weld::join_equal_corners(soup, task).map_err(|_| failure(MeshIoError::Stopped))?;
        let bounds = joined.mesh.bounds().filter(|_| !joined.mesh.is_empty());
        Ok(bounds.map(|bounds| HeldMesh {
            hash: joined.mesh.hash(),
            mesh: Arc::new(joined.mesh),
            bounds,
            left_out: joined.left_out,
        }))
    }

    /// The settings of an Import step that names this mesh.
    fn settings(&self, file_name: &str, not_read: &str) -> ParamValues {
        ParamValues::from([
            (name("file_name"), Value::Text(file_name.to_owned())),
            (name("mesh"), Value::Mesh(self.hash)),
            (name("left_out"), Value::Int(self.left_out as i64)),
            (name("not_read"), Value::Text(not_read.to_owned())),
        ])
    }
}

/// One model of a file.
struct HeldModel {
    name: String,
    colour: Option<[u8; 3]>,
    held: HeldMesh,
    copies: Vec<ReadCopy>,
}

/// The models of one file.
struct HeldFile {
    file_name: String,
    /// What the file holds and the models do not, as a sentence; empty for nothing.
    not_read: String,
    /// The box around all models and copies where the file puts them.
    layout: Box3,
    models: Vec<HeldModel>,
}

/// Where a copy stands, from the mesh of its model.
fn placement(copy: &ReadCopy) -> DAffine3 {
    DAffine3::from_translation(copy.shift) * DAffine3::from_rotation_z(copy.turn)
}

/// The kinds of content left behind, as one sentence; empty for none.
fn sentence(not_read: &[NotRead]) -> String {
    let words: Vec<&str> = not_read.iter().map(|kind| kind.text()).collect();
    match words.split_last() {
        None => String::new(),
        Some((only, [])) => format!("{only} were not read"),
        Some((last, before)) => format!("{} and {last} were not read", before.join(", ")),
    }
}

fn read(path: &Path, step: &mut dyn FnMut(f32) -> bool) -> Result<ReadFile, CommandError> {
    read_models(path, step).map_err(failure)
}

fn no_triangles(path: &Path) -> CommandError {
    failure(MeshIoError::NoTriangles {
        file: file_name(path),
    })
}

impl HeldFile {
    fn from(
        path: &Path,
        task: &TaskContext,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> Result<HeldFile, CommandError> {
        let file = read(path, step)?;
        let mut models = Vec::new();
        let mut layout: Option<Box3> = None;
        for model in file.models {
            let Some(held) = HeldMesh::join(&model.mesh, task)? else {
                continue;
            };
            let copies = model
                .copies
                .iter()
                .filter_map(|copy| placed_bounds(&held.mesh, &placement(copy)));
            layout = copies
                .chain([held.bounds])
                .chain(layout)
                .reduce(Box3::union);
            models.push(HeldModel {
                name: model.name.chars().take(NAME_CHARS).collect(),
                colour: model.colour,
                held,
                copies: model.copies,
            });
        }
        Ok(HeldFile {
            file_name: file_name(path),
            not_read: sentence(&file.not_read),
            layout: layout.ok_or_else(|| no_triangles(path))?,
            models,
        })
    }

    /// Whether the file gives more than one model, which then stay together in a group.
    fn is_group(&self) -> bool {
        self.models.len() > 1 || self.models.iter().any(|model| !model.copies.is_empty())
    }
}

/// The files a run names.
fn paths(value: Option<&Value>) -> Option<Vec<PathBuf>> {
    let Value::List(items) = value? else {
        return None;
    };
    items
        .iter()
        .map(|item| match item {
            Value::Path(path) => Some(path.clone()),
            _ => None,
        })
        .collect()
}

pub(super) fn import(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let paths = paths(params.get(&name("paths")))
        .filter(|paths| !paths.is_empty())
        .ok_or_else(|| refusal("Choose at least one model file."))?;
    let meshes = Arc::clone(start.meshes);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: paths.iter().map(|path| file_name(path)).collect(),
        work: Box::new(move |progress, task| {
            let mut files = Vec::new();
            for (index, path) in paths.iter().enumerate() {
                let mut step = |share| {
                    progress.part(index, share);
                    task.check().is_ok()
                };
                match HeldFile::from(path, task, &mut step) {
                    Ok(file) => files.push(file),
                    Err(error) => progress.fail_part(index, error.message()),
                }
                progress.part(index, 1.0);
            }
            if files.is_empty() {
                return Err(refusal("None of the files could be read."));
            }
            let finish: JobFinish = Box::new(move |context| add_files(context, &meshes, &files));
            Ok(finish)
        }),
    })
}

/// Adds the models of each file, the files in a row along x on the plate's surface: centred on an
/// empty plate, else to the right of what is there. The models of one file keep their places to
/// each other.
fn add_files(
    context: &mut CommandContext<'_>,
    meshes: &MeshStore,
    files: &[HeldFile],
) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let (plate, size) = document
        .objects_of_kind(&kind(PLATE))
        .next()
        .and_then(|plate| match plate.value(&name("size")) {
            Some(Value::Point3(size)) => Some((plate.id(), *size)),
            _ => None,
        })
        .ok_or_else(|| refusal("The project has no plate."))?;
    let there = document
        .objects_of_kind(&kind(MODEL))
        .filter(|model| model.value(&name("plate")) == Some(&Value::Ref(Some(plate))))
        .filter_map(|model| context.shapes().world_box(model.id()))
        .reduce(Box3::union);
    let row: f64 = files.iter().map(|file| file.layout.size().x).sum::<f64>()
        + GAP_MM * (files.len() - 1) as f64;
    let mut left = there.map_or((size.x - row) / 2.0, |there| there.max.x + GAP_MM);
    for model in files.iter().flat_map(|file| &file.models) {
        meshes.add(model.held.hash, Arc::clone(&model.held.mesh));
    }
    let added = context.edit(|edit| {
        let mut added = Vec::new();
        for file in files {
            let centre = file.layout.centre();
            let shift = DVec3::new(
                left - file.layout.min.x,
                size.y / 2.0 - centre.y,
                -file.layout.min.z,
            );
            left += file.layout.size().x + GAP_MM;
            let group = if file.is_group() {
                let title: String = Path::new(&file.file_name)
                    .file_stem()
                    .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
                    .chars()
                    .take(NAME_CHARS)
                    .collect();
                let group = ParamValues::from([
                    (name("name"), Value::Text(title)),
                    (name("plate"), Value::Ref(Some(plate))),
                    (name("pivot"), Value::Point3(centre + shift)),
                ]);
                Some(edit.insert(&kind(GROUP), group)?)
            } else {
                None
            };
            added.extend(group);
            for model in &file.models {
                let pivot = model.held.bounds.centre();
                let mut settings = model.held.settings(&file.file_name, &file.not_read);
                settings.insert(name("reference_point"), Value::Point3(pivot));
                let import = edit.insert(&kind(IMPORT), settings)?;
                let place = ParamValues::from([
                    (name("input"), Value::Ref(Some(import))),
                    (name("move"), Value::Point3(shift)),
                    (name("pivot"), Value::Point3(pivot)),
                ]);
                let place = edit.insert(&kind(PLACE), place)?;
                let mut values = ParamValues::from([
                    (name("name"), Value::Text(model.name.clone())),
                    (name("plate"), Value::Ref(Some(plate))),
                    (name("last"), Value::Ref(Some(place))),
                    (name("parent"), Value::Ref(group)),
                ]);
                if let Some([red, green, blue]) = model.colour {
                    let colour = format!("#{red:02x}{green:02x}{blue:02x}");
                    values.insert(name("colour"), Value::Text(colour));
                }
                let made = edit.insert(&kind(MODEL), values)?;
                // A copy turns about the file's vertical; a spot turns about the model's pivot.
                let spots: Vec<CopySpot> = model
                    .copies
                    .iter()
                    .map(|copy| CopySpot {
                        turn: copy.turn,
                        shift: placement(copy).transform_point3(pivot) - pivot,
                    })
                    .collect();
                if !spots.is_empty() {
                    copies::add_copies(edit, made, &spots)?;
                }
                if group.is_none() {
                    added.push(made);
                }
            }
        }
        Ok(added)
    })?;
    context.set_selection(Selection::from_ids(added));
    Ok(())
}

/// All models and copies of the file as one mesh.
fn one_mesh(
    path: &Path,
    task: &TaskContext,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(HeldMesh, String), CommandError> {
    let file = read(path, step)?;
    let mut soup = Mesh::default();
    for model in &file.models {
        let places = model.copies.iter().map(placement);
        for place in std::iter::once(DAffine3::IDENTITY).chain(places) {
            let base = soup.vertices.len() as u32;
            soup.vertices.extend(
                model
                    .mesh
                    .vertices
                    .iter()
                    .map(|corner| place.transform_point3(corner.as_dvec3()).as_vec3()),
            );
            let faces = model.mesh.faces.iter();
            soup.faces
                .extend(faces.map(|face| face.map(|corner| base + corner)));
        }
    }
    let held = HeldMesh::join(&soup, task)?.ok_or_else(|| no_triangles(path))?;
    Ok((held, sentence(&file.not_read)))
}

pub(super) fn replace_file(
    start: &JobStart<'_>,
    params: &ParamValues,
) -> Result<JobWork, CommandError> {
    let document = start.session.editor().document();
    let step = match params.get(&name("step")) {
        Some(&Value::Ref(Some(step))) => Some(step),
        _ => start.session.selected_step(),
    }
    .filter(|&step| {
        document
            .object(step)
            .is_some_and(|object| *object.kind() == kind(IMPORT))
    })
    .ok_or_else(|| refusal("Only an Import step has a file to replace."))?;
    let path = path(params);
    let meshes = Arc::clone(start.meshes);
    let old = match document
        .object(step)
        .and_then(|object| object.value(&name("mesh")))
    {
        Some(&Value::Mesh(hash)) => Some(hash),
        _ => None,
    };
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            let (held, not_read) = one_mesh(&path, task, &mut watch(task))?;
            let finish: JobFinish = Box::new(move |context| {
                // Asked before the mesh is added, which may be this very one.
                let was_missing = old.is_some_and(|hash| !meshes.has(hash));
                meshes.add(held.hash, Arc::clone(&held.mesh));
                context.edit(|edit| {
                    for (setting, value) in held.settings(&file_name(&path), &not_read) {
                        edit.set(step, &setting, value)?;
                    }
                    Ok(())
                })?;
                // The project file lacks the mesh, also when no setting has changed.
                if was_missing {
                    context.editor_mut().mark_unsaved();
                }
                Ok(())
            });
            Ok(finish)
        }),
    })
}
