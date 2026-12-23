// SPDX-License-Identifier: AGPL-3.0-only
use std::io::Write;
use std::sync::Arc;

use glam::{DVec3, Vec3};
use serde_json::json;
use vulcan_geom::Mesh;
use vulcan_geom::view::{CameraPose, ViewCamera};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::*;
use crate::{
    Editor, KindId, KindSchema, Message, ParamDef, ParamName, ParamSchema, ParamType, ParamValues,
    Value,
};

fn name(text: &str) -> ParamName {
    ParamName::new(text).unwrap()
}

fn kind() -> KindId {
    KindId::parse("step.sample").unwrap()
}

fn param(text: &str, ty: ParamType, default: Value) -> ParamDef {
    ParamDef {
        name: name(text),
        label: text.to_owned(),
        ty,
        default: Some(default),
        help: String::new(),
    }
}

fn catalog() -> Catalog {
    let input = ParamType::Ref {
        kinds: Vec::new(),
        optional: true,
    };
    let params = ParamSchema::new(vec![
        param("input", input, Value::Ref(None)),
        param("mesh", ParamType::Any, Value::List(Vec::new())),
        param("frozen", ParamType::Bool, Value::Bool(false)),
        param("kept_meshes", ParamType::Any, Value::List(Vec::new())),
        param("move", ParamType::Point3, Value::Point3(DVec3::ZERO)),
    ])
    .unwrap();
    let mut catalog = Catalog::new();
    catalog
        .add_kind(KindSchema {
            id: kind(),
            label: "Sample".to_owned(),
            params,
        })
        .unwrap();
    catalog
}

/// An empty folder for one test.
fn folder(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("vulcan-project-{test}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A one-triangle mesh added to `store`.
fn add_mesh(store: &MeshStore, size: f32) -> MeshHash {
    let mesh = Mesh::new(vec![Vec3::ZERO, Vec3::X * size, Vec3::Y], vec![[0, 1, 2]]);
    let hash = mesh.hash();
    store.add(hash, Arc::new(mesh));
    hash
}

/// A project with a frozen step, and a history that branches and names a mesh the document no
/// longer does.
fn project(store: &MeshStore) -> Snapshot {
    let [used, kept, abandoned] = [1.0, 2.0, 3.0].map(|size| add_mesh(store, size));
    let label = Message::parse("graph.edit")
        .unwrap()
        .with_arg(name("size"), Value::mm(2.5));
    let mut editor = Editor::new(Arc::new(catalog()));
    let edit = |editor: &mut Editor, values: Vec<(&str, Value)>| {
        let values: ParamValues = values.into_iter().map(|(n, v)| (name(n), v)).collect();
        editor
            .edit(&label, None, |t| t.insert(&kind(), values))
            .unwrap()
    };
    let first = edit(&mut editor, vec![("mesh", Value::Mesh(used))]);
    edit(&mut editor, vec![("mesh", Value::Mesh(abandoned))]);
    editor.undo().unwrap();
    edit(
        &mut editor,
        vec![
            ("input", Value::Ref(Some(first))),
            ("frozen", Value::Bool(true)),
            ("kept_meshes", Value::List(vec![Value::Mesh(kept)])),
            ("move", Value::Point3(DVec3::new(0.1, -2.0, 3.0))),
        ],
    );
    let view = ViewState {
        active: ViewCamera::Top,
        cameras: BTreeMap::from([(ViewCamera::Free, CameraPose::free_default())]),
        shown: BTreeMap::from([(first, first)]),
        open_folds: BTreeSet::from([first]),
    };
    Snapshot {
        document: editor.document().clone(),
        history: editor.history().clone(),
        view,
    }
}

fn save_to(path: &Path, project: &Snapshot, store: &MeshStore) {
    save(path, project, store, &mut |_| true).unwrap();
}

fn open_from(path: &Path, store: &MeshStore) -> Result<Loaded, ProjectError> {
    open(path, &catalog(), store, &mut |_| true)
}

/// Writes `to` as a copy of the project `from`, with the entry `changed` holding `content`, or left
/// out when that is `None`.
fn rewrite(from: &Path, to: &Path, changed: &str, content: Option<serde_json::Value>) {
    let mut source = ZipArchive::new(File::open(from).unwrap()).unwrap();
    let mut target = ZipWriter::new(File::create(to).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for index in 0..source.len() {
        let entry = source.by_index_raw(index).unwrap();
        if entry.name().unwrap() != changed {
            target.raw_copy_file(entry).unwrap();
        }
    }
    if let Some(content) = content {
        target.start_file(changed, options).unwrap();
        target.write_all(content.to_string().as_bytes()).unwrap();
    }
    target.finish().unwrap();
}

fn manifest(version: u64, oldest_reader: u64) -> Option<serde_json::Value> {
    Some(json!({ "format": "vulcan", "version": version, "oldest_reader": oldest_reader }))
}

#[test]
fn a_project_with_side_branches_and_a_frozen_step_round_trips() {
    let folder = folder("round-trip");
    let store = MeshStore::new(folder.join("saved"));
    let saved = project(&store);
    let path = folder.join("a.vulcan");
    save_to(&path, &saved, &store);

    let reopened = MeshStore::new(folder.join("opened"));
    let loaded = open_from(&path, &reopened).unwrap();

    assert_eq!(loaded.warnings, []);
    let read = loaded.snapshot;
    assert_eq!(read.document.content(), saved.document.content());
    assert_eq!(read.document.next_id(), saved.document.next_id());
    assert_eq!(
        format!("{:?}", read.history),
        format!("{:?}", saved.history)
    );
    assert_eq!(read.view, saved.view);
    let meshes = named_meshes(&saved.document, &saved.history);
    assert_eq!(meshes.len(), 3);
    for hash in meshes {
        assert!(reopened.get(hash).is_ok());
    }
    trash::delete(folder).unwrap();
}

#[test]
fn a_newer_file_that_we_can_read_keeps_its_unknown_step() {
    let folder = folder("newer-readable");
    let store = MeshStore::new(folder.join("meshes"));
    let mut newer = project(&store);
    let unknown = ObjectId::from_raw(40).unwrap();
    let values: ParamValues = [
        (name("turn"), Value::Rotation(DVec3::X)),
        (
            name("list"),
            Value::List(vec![Value::Int(3), Value::rad(0.5)]),
        ),
        (name("mode"), Value::Choice("thick".to_owned())),
    ]
    .into();
    newer.document.insert_unknown(
        unknown,
        KindId::parse("step.hollow").unwrap(),
        values.clone(),
    );
    let [first, second, third] = ["a.vulcan", "b.vulcan", "c.vulcan"].map(|f| folder.join(f));
    save_to(&first, &newer, &store);
    rewrite(&first, &second, manifest::ENTRY, manifest(2, 1));

    let loaded = open_from(&second, &store).unwrap();
    assert_eq!(loaded.warnings, [LoadWarning::UnknownStep(unknown)]);
    save_to(&third, &loaded.snapshot, &store);
    let again = open_from(&third, &store).unwrap().snapshot;

    assert_eq!(again.document.object(unknown).unwrap().values(), &values);
    trash::delete(folder).unwrap();
}

#[test]
fn a_newer_file_that_we_cannot_read_is_refused() {
    let folder = folder("newer-unreadable");
    let store = MeshStore::new(folder.join("meshes"));
    let [first, second] = ["a.vulcan", "b.vulcan"].map(|f| folder.join(f));
    save_to(&first, &project(&store), &store);
    rewrite(&first, &second, manifest::ENTRY, manifest(2, 2));

    let error = open_from(&second, &store).unwrap_err();

    assert_eq!(error.to_string(), "This project needs a newer Vulcan.");
    trash::delete(folder).unwrap();
}

#[test]
fn a_project_with_a_missing_mesh_opens_with_a_warning() {
    let folder = folder("missing-mesh");
    let store = MeshStore::new(folder.join("saved"));
    let saved = project(&store);
    let [first, second] = ["a.vulcan", "b.vulcan"].map(|f| folder.join(f));
    save_to(&first, &saved, &store);
    let missing = named_meshes(&saved.document, &saved.history)[0];
    let entry = format!("meshes/{}.mesh", missing.to_hex());
    rewrite(&first, &second, &entry, None);

    let loaded = open_from(&second, &MeshStore::new(folder.join("opened"))).unwrap();

    assert_eq!(loaded.warnings, [LoadWarning::MeshMissing(missing)]);
    assert_eq!(loaded.snapshot.document.content(), saved.document.content());
    trash::delete(folder).unwrap();
}
