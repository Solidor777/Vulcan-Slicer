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
use vulcan_graph::scene::{self, GROUP, IMPORT, MODEL, PLACE, PLATE};
use vulcan_graph::{ObjectId, ParamValues, Value};
use vulcan_io::{
    Format, MeshIoError, MeshStore, NotRead, ReadCopy, ReadFile, file_name, read_models,
};
use vulcan_task::{Queue, TaskContext};

use super::{NOT_AN_IMPORT_TEXT, failure, kind, path, refusal, unit_mm, watch};
use crate::command::plain;
use crate::{
    CommandContext, CommandError, JobFinish, JobKind, JobStart, JobWork, Selection, Session,
};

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
    /// What the status says of the parts that cut holes.
    holes: Option<String>,
    /// The box around all models and copies where the file puts them.
    layout: Box3,
    models: Vec<HeldModel>,
}

/// Where a copy stands, from the mesh of its model.
fn placement(copy: &ReadCopy) -> DAffine3 {
    DAffine3::from_translation(copy.shift) * DAffine3::from_rotation_z(copy.turn)
}

/// What the status says after reading a file that has parts that cut holes.
fn holes_said(not_read: &[NotRead], file_name: &str) -> Option<String> {
    not_read.iter().find_map(|&kind| match kind {
        NotRead::CuttingParts(1) => Some(format!(
            "1 part that cuts a hole in {file_name} was not used."
        )),
        NotRead::CuttingParts(count) => Some(format!(
            "{count} {} in {file_name} were not used.",
            kind.text()
        )),
        _ => None,
    })
}

/// What was left behind, the parts that cut holes first; empty for nothing.
fn sentence(not_read: &[NotRead]) -> String {
    let mut holes = None;
    let mut words = Vec::new();
    for &kind in not_read {
        match kind {
            NotRead::CuttingParts(1) => {
                holes = Some("1 part that cuts a hole was not used".to_owned());
            }
            NotRead::CuttingParts(count) => {
                holes = Some(format!("{count} {} were not used", kind.text()));
            }
            _ => words.push(kind.text()),
        }
    }
    let others = match words.split_last() {
        None => None,
        Some((only, [])) => Some(format!("{only} were not read")),
        Some((last, before)) => Some(format!("{} and {last} were not read", before.join(", "))),
    };
    holes
        .into_iter()
        .chain(others)
        .collect::<Vec<_>>()
        .join("; ")
}

/// The models of the file at `path` in millimetres. A file that states no unit is in one of
/// `unit_mm` millimetres.
fn read(
    path: &Path,
    unit_mm: f32,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<ReadFile, CommandError> {
    let mut file = read_models(path, step).map_err(failure)?;
    if Format::of(path).is_some_and(|format| !format.states_unit()) {
        for model in &mut file.models {
            for corner in &mut model.mesh.vertices {
                *corner *= unit_mm;
            }
        }
    }
    Ok(file)
}

fn no_triangles(path: &Path) -> CommandError {
    failure(MeshIoError::NoTriangles {
        file: file_name(path),
    })
}

impl HeldFile {
    fn from(
        path: &Path,
        unit_mm: f32,
        task: &TaskContext,
        step: &mut dyn FnMut(f32) -> bool,
    ) -> Result<HeldFile, CommandError> {
        let file = read(path, unit_mm, step)?;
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
            holes: holes_said(&file.not_read, &file_name(path)),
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
    let unit_mm = unit_mm(params);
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
                match HeldFile::from(path, unit_mm, task, &mut step) {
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
    let holes: Vec<&str> = files
        .iter()
        .filter_map(|file| file.holes.as_deref())
        .collect();
    if !holes.is_empty() {
        context.say(plain(holes.join(" ")));
    }
    Ok(())
}

/// The mesh that takes the place of the mesh of the model named `model`: the one object of the
/// file with that name, else all models and copies of the file as one mesh. With it, what of the
/// file was left behind, and what the status says, empty for nothing.
fn one_mesh(
    path: &Path,
    model: &str,
    unit_mm: f32,
    task: &TaskContext,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(HeldMesh, String, String), CommandError> {
    let file = read(path, unit_mm, step)?;
    let mut named = file
        .models
        .iter()
        .filter(|object| object.name.chars().take(NAME_CHARS).eq(model.chars()));
    // A name that several objects share picks none of them.
    let named = named.next().filter(|_| named.next().is_none());
    let objects = named.map_or(&file.models[..], std::slice::from_ref);
    let mut soup = Mesh::default();
    let mut joined = 0;
    for object in objects {
        // The copies of a named object are models of the project, which keep their places.
        let copies = object.copies.iter().filter(|_| named.is_none());
        let places = copies.map(placement);
        for place in std::iter::once(DAffine3::IDENTITY).chain(places) {
            joined += 1;
            let base = soup.vertices.len() as u32;
            soup.vertices.extend(
                object
                    .mesh
                    .vertices
                    .iter()
                    .map(|corner| place.transform_point3(corner.as_dvec3()).as_vec3()),
            );
            let faces = object.mesh.faces.iter();
            soup.faces
                .extend(faces.map(|face| face.map(|corner| base + corner)));
        }
    }
    let held = HeldMesh::join(&soup, task)?.ok_or_else(|| no_triangles(path))?;
    let file_name = file_name(path);
    let all = (joined > 1).then(|| format!("All objects of {file_name} were joined into one."));
    let said = all
        .into_iter()
        .chain(holes_said(&file.not_read, &file_name));
    Ok((
        held,
        sentence(&file.not_read),
        said.collect::<Vec<_>>().join(" "),
    ))
}

/// The Import step whose file a run replaces: the one it names, else the selected one.
pub(super) fn replaced_step(session: &Session, params: &ParamValues) -> Option<ObjectId> {
    let document = session.editor().document();
    let step = match params.get(&name("step")) {
        Some(&Value::Ref(Some(step))) => Some(step),
        _ => session.selected_step(),
    };
    step.filter(|&step| {
        document
            .object(step)
            .is_some_and(|object| *object.kind() == kind(IMPORT))
    })
}

pub(super) fn replace_file(
    start: &JobStart<'_>,
    params: &ParamValues,
) -> Result<JobWork, CommandError> {
    let document = start.session.editor().document();
    let step = replaced_step(start.session, params).ok_or_else(|| refusal(NOT_AN_IMPORT_TEXT))?;
    let path = path(params);
    let unit_mm = unit_mm(params);
    let meshes = Arc::clone(start.meshes);
    let model = document
        .objects_of_kind(&kind(MODEL))
        .find(|model| scene::steps_of(document, model.id()).contains(&step))
        .and_then(|model| match model.value(&name("name")) {
            Some(Value::Text(text)) => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default();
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
            let (held, not_read, said) = one_mesh(&path, &model, unit_mm, task, &mut watch(task))?;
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
                if !said.is_empty() {
                    context.say(plain(said));
                }
                Ok(())
            });
            Ok(finish)
        }),
    })
}
