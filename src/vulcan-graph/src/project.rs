// SPDX-License-Identifier: GPL-3.0-only
//! The project file: a document, its history and its view, saved and opened.
//!
//! A `.vulcan` file is a ZIP of `manifest.json`, `graph.json`, `history.json`, `view.json`,
//! `results.json` and one `meshes/<hash>.mesh` entry per mesh. The same four parts after the
//! manifest, as files on their own, are what autosave writes to the working folder.
//!
//! The document is the person's work and the history and the view are not: a graph that cannot be
//! read refuses the project, while a history or a view that cannot be read is dropped with a
//! warning. So are saved supports that cannot be read, and their steps make them again.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::Path;
pub use values::{value_from_json, value_to_json};

use vulcan_geom::MeshHash;
use vulcan_geom::view::{CameraPose, ViewCamera};
use vulcan_io::{MeshIoError, MeshStore, file_name, io_failure, write_beside};

use crate::eval::SavedSupports;
use crate::{Catalog, Document, History, ObjectId};

mod container;
mod history_json;
mod manifest;
mod records_json;
mod results_json;
mod values;
mod view_json;

#[cfg(test)]
mod tests;

vulcan_prof::group!(IO, "io");

/// What the views of a project show.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewState {
    /// The camera looked through.
    pub active: ViewCamera,
    /// Where each camera that has been used stands.
    pub cameras: BTreeMap<ViewCamera, CameraPose>,
    /// The step each model shows, from model to step.
    pub shown: BTreeMap<ObjectId, ObjectId>,
    /// The steps whose results are worked out and drawn faintly beside the shown ones.
    pub templates: BTreeSet<ObjectId>,
    /// The folds drawn open.
    pub open_folds: BTreeSet<ObjectId>,
    /// The layer on screen, counted from 0, the lowest.
    pub layer: u32,
    /// Whether `layer` was shown or asked for. Without, Preview opens at the middle layer.
    pub layer_chosen: bool,
    /// The lowest layer on screen, counted from 0, at most `layer`; `None` shows from the plate.
    pub layer_from: Option<u32>,
    /// The cut through the view, when there is one.
    pub section: Option<Section>,
}

/// A cut through what the 3D view draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    /// Which way it cuts.
    pub axis: SectionAxis,
    /// Where it cuts, in millimetres.
    pub at_mm: f64,
}

/// The direction of a [`Section`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionAxis {
    /// Level with the layers.
    Layers,
    /// Across the X axis.
    X,
    /// Across the Y axis.
    Y,
}

impl Default for ViewState {
    /// The free camera, with no pose stored, every model showing as usual, no template, every
    /// fold closed, the lowest layer and no section.
    fn default() -> ViewState {
        ViewState {
            active: ViewCamera::Free,
            cameras: BTreeMap::new(),
            shown: BTreeMap::new(),
            templates: BTreeSet::new(),
            open_folds: BTreeSet::new(),
            layer: 0,
            layer_chosen: false,
            layer_from: None,
            section: None,
        }
    }
}

/// Everything a project stores, as it is at one moment.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// The records.
    pub document: Document,
    /// The edits that led to the records.
    pub history: History,
    /// What the views show.
    pub view: ViewState,
    /// The supports the steps gave.
    pub results: Vec<SavedSupports>,
}

/// A project that was read, and what the person should know about the reading.
#[derive(Debug)]
pub struct Loaded {
    /// The project.
    pub snapshot: Snapshot,
    /// What did not come through whole.
    pub warnings: Vec<LoadWarning>,
}

/// Something a load could not bring through whole.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadWarning {
    /// The record is of a kind the catalog does not define. It is kept as stored.
    UnknownStep(ObjectId),
    /// The file holds no whole copy of the mesh.
    MeshMissing(MeshHash),
    /// The history could not be read, so it is empty.
    HistoryLost,
    /// The view could not be read, so it is the default one.
    ViewLost,
    /// The saved supports could not be read, so their steps make them again.
    ResultsLost,
}

/// Why a project could not be saved or opened. The text is one plain sentence for a person.
#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    /// The file's oldest reader is newer than this program.
    #[error("This project needs a newer Vulcan.")]
    Newer,
    /// The file has a layout this program no longer reads.
    #[error("This project was saved by an early test version of Vulcan and cannot be opened.")]
    Older,
    /// The file is not a project.
    #[error("{file} is not a Vulcan project.")]
    NotProject {
        /// The file's name.
        file: String,
    },
    /// A part the project cannot do without does not read.
    #[error("The {part} part of this project cannot be read.")]
    Damaged {
        /// The name of the part.
        part: &'static str,
    },
    /// The disk has no room for what was to be written.
    #[error("Could not save: the disk is full.")]
    DiskFull,
    /// Reading or writing failed.
    #[error("{file} could not be used: {reason}.")]
    Io {
        /// The name of the file or folder.
        file: String,
        /// What went wrong.
        reason: String,
    },
    /// A mesh could not be written to the working folder.
    #[error(transparent)]
    Mesh(#[from] MeshIoError),
    /// The caller asked to stop.
    #[error("Stopped.")]
    Stopped,
}

impl ProjectError {
    /// The error for a failure on `path`: `DiskFull` when there is no room, else `Io`.
    fn io(path: &Path, error: &io::Error) -> ProjectError {
        match io_failure(path, error) {
            Some((file, reason)) => ProjectError::Io { file, reason },
            None => ProjectError::DiskFull,
        }
    }
}

/// Saves `project` to `path`, with every mesh the document or the history names that `meshes`
/// has. A mesh the store lacks is one that was already missing when the project was opened, and is
/// left out.
///
/// `step` is told the fraction of the mesh bytes written and stops the save by returning false.
/// The file is written beside `path` and renamed to it, so on any failure `path` is as it was.
pub fn save(
    path: &Path,
    project: &Snapshot,
    meshes: &MeshStore,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<(), ProjectError> {
    vulcan_prof::scope!(IO, "io.save");
    meshes.write_waiting()?;
    let mut files = Vec::new();
    for hash in named_meshes(&project.document, &project.history) {
        let file = meshes.file(hash);
        if file.exists() {
            files.push((hash, file));
        } else {
            tracing::warn!(mesh = %hash.to_hex(), "a missing mesh is left out of the save");
        }
    }
    let mut entries = vec![(manifest::ENTRY, manifest::to_json())];
    entries.extend(small_files(project));
    entries.push((
        results_json::ENTRY,
        results_json::to_bytes(&project.results),
    ));
    write_beside(
        path,
        |error| ProjectError::io(path, &error),
        |out| container::write(out, path, &entries, &files, step),
    )
}

/// Opens the project at `path` and copies its meshes into the folder of `meshes`. A read that fails
/// refuses the opening.
///
/// `step` is told the fraction of the mesh bytes copied and stops the opening by returning false.
pub fn open(
    path: &Path,
    catalog: &Catalog,
    meshes: &MeshStore,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<Loaded, ProjectError> {
    vulcan_prof::scope!(IO, "io.open");
    let file = File::open(path).map_err(|error| ProjectError::io(path, &error))?;
    open_from(file, path, catalog, meshes, step)
}

/// Opens the project in `source`, the content of the file at `path`.
fn open_from(
    source: impl Read + Seek,
    path: &Path,
    catalog: &Catalog,
    meshes: &MeshStore,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<Loaded, ProjectError> {
    // A part that cannot be read for a failure of the disk or network looks like a damaged one,
    // which the project would be opened without.
    let fault = OnceCell::new();
    let source = container::Noted {
        source,
        fault: &fault,
    };
    let loaded = read_archive(source, path, catalog, meshes, step);
    match fault.into_inner() {
        Some(error) => Err(ProjectError::io(path, &error)),
        None => loaded,
    }
}

/// Reads the parts and meshes of the project in `source`, leaving out what is damaged.
fn read_archive(
    source: impl Read + Seek,
    path: &Path,
    catalog: &Catalog,
    meshes: &MeshStore,
    step: &mut dyn FnMut(f32) -> bool,
) -> Result<Loaded, ProjectError> {
    let mut archive = container::Reader::new(source, path)?;
    let manifest = archive
        .entry(manifest::ENTRY)
        .ok_or_else(|| ProjectError::NotProject {
            file: file_name(path),
        })?;
    manifest::check(&manifest, path)?;
    let mut loaded = read_parts(
        archive.entry(records_json::ENTRY),
        archive.entry(history_json::ENTRY),
        archive.entry(view_json::ENTRY),
        archive.entry(results_json::ENTRY),
        catalog,
    )?;
    let named = named_meshes(&loaded.snapshot.document, &loaded.snapshot.history);
    let missing = archive.copy_meshes(&named, meshes, step)?;
    // The mesh warnings come before those about the history and the view.
    let at = loaded
        .warnings
        .iter()
        .take_while(|warning| matches!(warning, LoadWarning::UnknownStep(_)))
        .count();
    loaded
        .warnings
        .splice(at..at, missing.into_iter().map(LoadWarning::MeshMissing));
    Ok(loaded)
}

/// Writes `graph.json`, `history.json`, `view.json` and `results.json` of `project` into `folder`,
/// each written beside its file and swapped with it. A `results.json` that already holds results
/// of the same keys and versions is left as it is.
pub fn write_small_files(folder: &Path, project: &Snapshot) -> Result<(), ProjectError> {
    vulcan_prof::scope!(IO, "io.write_small_files");
    let write = |name: &str, content: Vec<u8>| {
        let path = folder.join(name);
        let failed = |error: io::Error| ProjectError::io(&path, &error);
        write_beside(&path, failed, |out| out.write_all(&content).map_err(failed))
    };
    for (name, content) in small_files(project) {
        write(name, content)?;
    }
    // A key names what a result holds, so the same keys and versions mean the same content.
    let held = fs::read(folder.join(results_json::ENTRY))
        .ok()
        .and_then(|bytes| results_json::names(&bytes));
    if held != Some(results_json::names_of(&project.results)) {
        write(
            results_json::ENTRY,
            results_json::to_bytes(&project.results),
        )?;
    }
    Ok(())
}

/// Reads the project that [`write_small_files`] wrote into `folder`.
pub fn read_small_files(folder: &Path, catalog: &Catalog) -> Result<Loaded, ProjectError> {
    vulcan_prof::scope!(IO, "io.read_small_files");
    // A part that is absent counts as damaged; one that is there and cannot be read does not.
    let part = |name| {
        let path = folder.join(name);
        match fs::read(&path) {
            Ok(content) => Ok(Some(content)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(ProjectError::io(&path, &error)),
        }
    };
    read_parts(
        part(records_json::ENTRY)?,
        part(history_json::ENTRY)?,
        part(view_json::ENTRY)?,
        part(results_json::ENTRY)?,
        catalog,
    )
}

/// The names and bytes of the graph, history and view parts of `project`.
fn small_files(project: &Snapshot) -> [(&'static str, Vec<u8>); 3] {
    [
        (
            records_json::ENTRY,
            values::bytes(&records_json::to_json(&project.document)),
        ),
        (
            history_json::ENTRY,
            values::bytes(&history_json::to_json(&project.history)),
        ),
        (
            view_json::ENTRY,
            values::bytes(&view_json::to_json(&project.view)),
        ),
    ]
}

/// The project of the four parts after the manifest, each `None` when it could not be read.
fn read_parts(
    graph: Option<Vec<u8>>,
    history: Option<Vec<u8>>,
    view: Option<Vec<u8>>,
    results: Option<Vec<u8>>,
    catalog: &Catalog,
) -> Result<Loaded, ProjectError> {
    let document = graph
        .and_then(|bytes| records_json::from_json(&values::parse(&bytes)?, catalog))
        .ok_or(ProjectError::Damaged {
            part: records_json::ENTRY,
        })?;
    let mut warnings: Vec<LoadWarning> = document
        .objects()
        .filter(|object| catalog.kind(object.kind()).is_none())
        .map(|object| LoadWarning::UnknownStep(object.id()))
        .collect();
    let history = history
        .and_then(|bytes| history_json::from_json(&values::parse(&bytes)?, &document, catalog))
        // A damaged history may not lead to the document. Walking it back to the start shows that.
        .filter(|history| history.clone().jump(None, &mut document.clone()).is_ok())
        .unwrap_or_else(|| {
            warnings.push(LoadWarning::HistoryLost);
            History::default()
        });
    let view = view
        .and_then(|bytes| view_json::from_json(&values::parse(&bytes)?))
        .unwrap_or_else(|| {
            warnings.push(LoadWarning::ViewLost);
            ViewState::default()
        });
    let results = results
        .and_then(|bytes| results_json::from_bytes(&bytes))
        .unwrap_or_else(|| {
            warnings.push(LoadWarning::ResultsLost);
            Vec::new()
        });
    Ok(Loaded {
        snapshot: Snapshot {
            document,
            history,
            view,
            results,
        },
        warnings,
    })
}

/// The meshes the document or the history names, in hash order.
fn named_meshes(document: &Document, history: &History) -> Vec<MeshHash> {
    let mut named: Vec<MeshHash> = document
        .meshes()
        .union(&history.meshes())
        .copied()
        .collect();
    named.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    named
}
