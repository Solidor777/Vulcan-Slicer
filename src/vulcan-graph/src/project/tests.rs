// SPDX-License-Identifier: AGPL-3.0-only
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{DVec3, Vec3};
use serde_json::json;
use vulcan_geom::Mesh;
use vulcan_geom::view::{CameraPose, ViewCamera};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use vulcan_support::{
    Base, Braces, EditResult, EditState, Group, Raft, RuleResult, Shape, SupportSet, SupportType,
};

use super::*;
use crate::{
    Editor, ItemKind, KindId, KindSchema, Message, ParamDef, ParamName, ParamSchema, ParamType,
    ParamValues, Unit, Value, scene,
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
    catalog_of(rules())
}

/// A catalog of the one kind of step, whose list of rules is `rules`.
fn catalog_of(rules: ParamType) -> Catalog {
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
        param("rules", rules, Value::Items(Vec::new())),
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

/// A list of items of two kinds, whose settings hold a number, a spot and a list of spots.
fn rules() -> ParamType {
    rules_of(true)
}

/// [`rules`], with the force of a rule for overhangs or without it.
fn rules_of(with_force: bool) -> ParamType {
    let number = |unit| ParamType::Number {
        unit,
        min: 0.0,
        max: 100.0,
    };
    let spots = ParamType::List {
        item: Box::new(ParamType::Spot),
        min_len: 0,
        max_len: 8,
    };
    let spot = Value::Spot {
        at: DVec3::ZERO,
        facing: DVec3::NEG_Z,
        origin: 0,
    };
    let kind = |id: &str, params: Vec<ParamDef>| ItemKind {
        id: name(id),
        label: id.to_owned(),
        params: ParamSchema::new(params).unwrap(),
    };
    ParamType::Items {
        kinds: vec![
            kind(
                "overhangs",
                [
                    Some(param("spacing", number(Unit::Millimetre), Value::mm(4.0))),
                    with_force.then(|| param("force", number(Unit::Newton), newtons(30.0))),
                    Some(param(
                        "area",
                        number(Unit::SquareMillimetre),
                        square_mm(1.0),
                    )),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            kind(
                "remove",
                vec![
                    param("spot", ParamType::Spot, spot),
                    param("spots", spots, Value::List(Vec::new())),
                ],
            ),
        ],
        max_len: 8,
    }
}

fn newtons(value: f64) -> Value {
    Value::Number {
        value,
        unit: Unit::Newton,
    }
}

fn square_mm(value: f64) -> Value {
    Value::Number {
        value,
        unit: Unit::SquareMillimetre,
    }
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
        templates: BTreeSet::from([first]),
        open_folds: BTreeSet::from([first]),
        layer: 7,
        layer_chosen: true,
        layer_from: Some(3),
        section: Some(Section {
            axis: SectionAxis::X,
            at_mm: 12.5,
        }),
    };
    Snapshot {
        document: editor.document().clone(),
        history: editor.history().clone(),
        view,
        results: Vec::new(),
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
    vulcan_io::recycle(&folder).unwrap();
}

#[test]
fn templates_survive_a_save() {
    let folder = folder("templates");
    let store = MeshStore::new(folder.join("meshes"));
    let saved = project(&store);
    let path = folder.join("a.vulcan");
    save_to(&path, &saved, &store);

    let opened = open_from(&path, &store).unwrap().snapshot;

    assert_eq!(opened.view.templates, saved.view.templates);
    vulcan_io::recycle(&folder).unwrap();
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
    let kind = KindId::parse("step.hollow").unwrap();
    let object = crate::Object::new(unknown, kind, values.clone());
    assert!(newer.document.insert_object(object));
    newer.document.restore_next_id(unknown.next().unwrap());
    let [first, second, third] = ["a.vulcan", "b.vulcan", "c.vulcan"].map(|f| folder.join(f));
    save_to(&first, &newer, &store);
    rewrite(&first, &second, manifest::ENTRY, manifest(7, 5));

    let loaded = open_from(&second, &store).unwrap();
    assert_eq!(loaded.warnings, [LoadWarning::UnknownStep(unknown)]);
    save_to(&third, &loaded.snapshot, &store);
    let again = open_from(&third, &store).unwrap().snapshot;

    assert_eq!(again.document.object(unknown).unwrap().values(), &values);
    vulcan_io::recycle(&folder).unwrap();
}

#[test]
fn a_newer_file_that_we_cannot_read_is_refused() {
    let folder = folder("newer-unreadable");
    let store = MeshStore::new(folder.join("meshes"));
    let [first, second] = ["a.vulcan", "b.vulcan"].map(|f| folder.join(f));
    save_to(&first, &project(&store), &store);
    rewrite(&first, &second, manifest::ENTRY, manifest(7, 7));

    let error = open_from(&second, &store).unwrap_err();

    assert_eq!(error.to_string(), "This project needs a newer Vulcan.");
    vulcan_io::recycle(&folder).unwrap();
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
    vulcan_io::recycle(&folder).unwrap();
}

/// A file on a drive that stops answering for the bytes `broken`.
struct Flaky {
    file: Cursor<Vec<u8>>,
    broken: Range<u64>,
}

impl Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let from = self.file.position();
        if from < self.broken.end && from + buffer.len() as u64 > self.broken.start {
            return Err(io::Error::other("the drive is gone"));
        }
        self.file.read(buffer)
    }
}

impl Seek for Flaky {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

#[test]
fn a_failed_read_refuses_the_opening_and_is_not_taken_for_damage() {
    let folder = folder("failed-read");
    let store = MeshStore::new(folder.join("saved"));
    // Corners that do not compress, so that the mesh reaches far past what one read buffers.
    let corner = |i: u32| Vec3::splat((i.wrapping_mul(2_654_435_761) % 1_000_003) as f32);
    let mesh = Mesh::new((0..20_000).map(corner).collect(), vec![[0, 1, 2]]);
    let hash = mesh.hash();
    store.add(hash, Arc::new(mesh));
    let mut editor = Editor::new(Arc::new(catalog()));
    let label = Message::parse("graph.edit").unwrap();
    let values = ParamValues::from([(name("mesh"), Value::Mesh(hash))]);
    editor
        .edit(&label, None, |t| t.insert(&kind(), values))
        .unwrap();
    let saved = Snapshot {
        document: editor.document().clone(),
        history: editor.history().clone(),
        view: ViewState::default(),
        results: Vec::new(),
    };
    let path = folder.join("a.vulcan");
    save_to(&path, &saved, &store);
    let bytes = fs::read(&path).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let entry = archive
        .by_name(&format!("meshes/{}.mesh", hash.to_hex()))
        .unwrap();
    let middle = entry.data_start().unwrap() + entry.size() / 2;
    drop(entry);
    let source = Flaky {
        file: Cursor::new(bytes),
        broken: middle..middle + 1,
    };

    let opened = MeshStore::new(folder.join("opened"));
    let error = super::open_from(source, &path, &catalog(), &opened, &mut |_| true).unwrap_err();
    assert_eq!(
        error.to_string(),
        "a.vulcan could not be used: the drive is gone."
    );
    assert!(!opened.has(hash));

    // A part of a working folder that is there but cannot be read.
    write_small_files(&folder, &saved).unwrap();
    let history = folder.join(history_json::ENTRY);
    vulcan_io::recycle(&history).unwrap();
    fs::create_dir(&history).unwrap();
    let unread = read_small_files(&folder, &catalog());
    assert!(matches!(unread, Err(ProjectError::Io { .. })));
    vulcan_io::recycle(&folder).unwrap();
}

#[test]
fn items_survive_the_project_file() {
    let folder = folder("items");
    let store = MeshStore::new(folder.join("saved"));
    let spot = |x| Value::Spot {
        at: DVec3::new(x, 2.0, 3.0),
        facing: DVec3::new(0.0, 0.6, -0.8),
        origin: 0,
    };
    let ty = rules();
    let given = ParamValues::from([(name("force"), newtons(12.5))]);
    let first = ty.new_item(&name("overhangs"), &given, &[]).unwrap();
    let given = ParamValues::from([
        (name("spot"), spot(1.0)),
        (name("spots"), Value::List(vec![spot(4.0), spot(5.0)])),
    ]);
    let mut second = ty
        .new_item(&name("remove"), &given, std::slice::from_ref(&first))
        .unwrap();
    second.on = false;
    let items = Value::Items(vec![first, second]);
    let mut editor = Editor::new(Arc::new(catalog()));
    let label = Message::parse("graph.edit").unwrap();
    let values = ParamValues::from([(name("rules"), items.clone())]);
    let object = editor
        .edit(&label, None, |t| t.insert(&kind(), values))
        .unwrap();
    let saved = Snapshot {
        document: editor.document().clone(),
        history: editor.history().clone(),
        view: ViewState::default(),
        results: Vec::new(),
    };
    let path = folder.join("a.vulcan");
    save_to(&path, &saved, &store);

    let loaded = open_from(&path, &store).unwrap();

    assert_eq!(loaded.warnings, []);
    let read = loaded.snapshot.document.object(object).unwrap();
    assert_eq!(read.value(&name("rules")), Some(&items));
    vulcan_io::recycle(&folder).unwrap();
}

/// A set of supports with a type, a group, a rule and an edit, and no fins.
fn a_set() -> SupportSet {
    let size = SupportType {
        name: "Medium".to_owned(),
        tip_mm: 0.4,
        tip_depth_mm: 0.2,
        head_mm: 2.0,
        trunk_mm: 1.0,
        foot_mm: 4.0,
        foot_height_mm: 1.0,
        widest_trunk_mm: 2.0,
        most_tips: 4,
        distance_mm: 0.5,
        steepest_lean_deg: 45.0,
        small_pillars: false,
        tines: true,
        gap_mm: 0.6,
        tine_distance_mm: 4.0,
    };
    SupportSet {
        base: Base {
            lift_mm: 5.0,
            raft: Raft::None,
            braces: Braces::None,
            on_model: true,
        },
        passes: 1,
        types: vec![size.clone()],
        groups: vec![Group {
            size,
            shape: Shape::Tree,
            lean_deg: 45.0,
            spacing_mm: 4.0,
        }],
        tips: Vec::new(),
        trees: Vec::new(),
        braces: Vec::new(),
        fins: Vec::new(),
        rules: vec![RuleResult {
            rule: 1,
            tips: 0,
            unreached: Vec::new(),
            fins: 0,
            fin_layer_mm2: 0.0,
        }],
        edits: vec![EditResult {
            edit: 1,
            state: EditState::Held,
            lost: Vec::new(),
            dropped: Vec::new(),
            taken: Vec::new(),
            missing_mm: 0.0,
        }],
        tree_ends: Vec::new(),
        fin_ends: Vec::new(),
    }
}

/// The results entry of `set` as the layout before this one holds it: without what is about fins.
fn old_results(set: &SupportSet) -> serde_json::Value {
    let mut set = serde_json::to_value(set).unwrap();
    let drop = |object: &mut serde_json::Value, fields: &[&str]| {
        let object = object.as_object_mut().unwrap();
        for &field in fields {
            assert!(object.remove(field).is_some(), "{field}");
        }
    };
    let size = ["tines", "gap_mm", "tine_distance_mm"];
    drop(&mut set, &["fins", "fin_ends"]);
    drop(&mut set["types"][0], &size);
    drop(&mut set["groups"][0]["size"], &size);
    drop(&mut set["rules"][0], &["fins", "fin_layer_mm2"]);
    drop(&mut set["edits"][0], &["missing_mm"]);
    let hash = blake3::hash(b"supports").to_hex().to_string();
    json!({ "key": hash, "versions": hash, "set": set, "facts": "", "warnings": [] })
}

#[test]
fn a_project_of_the_version_before_opens_with_the_new_settings_at_their_defaults() {
    let folder = folder("version-before");
    let store = MeshStore::new(folder.join("meshes"));
    // A rule list that is put in and then changed, so that the history holds it on both sides.
    let made = |rules: ParamType| {
        let mut editor = Editor::new(Arc::new(catalog_of(rules.clone())));
        let label = Message::parse("graph.edit").unwrap();
        let items = |spacing_mm| {
            let given = ParamValues::from([(name("spacing"), Value::mm(spacing_mm))]);
            Value::Items(vec![
                rules.new_item(&name("overhangs"), &given, &[]).unwrap(),
            ])
        };
        let values = ParamValues::from([(name("rules"), items(4.0))]);
        let object = editor
            .edit(&label, None, |t| t.insert(&kind(), values))
            .unwrap();
        editor
            .edit(&label, None, |t| t.set(object, &name("rules"), items(5.0)))
            .unwrap();
        Snapshot {
            document: editor.document().clone(),
            history: editor.history().clone(),
            view: ViewState::default(),
            results: Vec::new(),
        }
    };
    let [first, second, third, fourth] =
        ["a.vulcan", "b.vulcan", "c.vulcan", "d.vulcan"].map(|f| folder.join(f));
    save_to(&first, &made(rules_of(false)), &store);
    rewrite(&first, &second, manifest::ENTRY, manifest(4, 4));
    let set = a_set();
    rewrite(
        &second,
        &third,
        results_json::ENTRY,
        Some(old_results(&set)),
    );

    let loaded = open_from(&third, &store).unwrap();

    assert_eq!(loaded.warnings, []);
    let read = loaded.snapshot;
    let now = made(rules());
    assert_eq!(read.document.content(), now.document.content());
    // The history walks back over the list as the records now hold it.
    let mut walked = [&read, &now].map(|snapshot| {
        let (document, history) = (snapshot.document.clone(), snapshot.history.clone());
        Editor::from_parts(document, history, Arc::new(catalog()))
    });
    for _ in 0..2 {
        let [old, new] = walked.each_mut().map(|editor| editor.undo().unwrap());
        assert!(old && new);
        assert_eq!(
            walked[0].document().content(),
            walked[1].document().content()
        );
    }
    assert_eq!(*read.results[0].set, set);

    save_to(&fourth, &read, &store);
    let mut saved = ZipArchive::new(File::open(&fourth).unwrap()).unwrap();
    let manifest_entry = saved.by_name(manifest::ENTRY).unwrap();
    let written: serde_json::Value = serde_json::from_reader(manifest_entry).unwrap();
    assert_eq!(written["version"], 6);
    assert_eq!(written["oldest_reader"], 6);
    drop(saved);
    rewrite(&first, &second, manifest::ENTRY, manifest(3, 3));
    let refused = open_from(&second, &store).unwrap_err();
    assert!(matches!(refused, ProjectError::Older), "{refused}");
    vulcan_io::recycle(&folder).unwrap();
}

/// Takes the setting `setting` out of every set of values in `json`, and counts them.
fn take_out(json: &mut serde_json::Value, setting: &str) -> usize {
    match json {
        serde_json::Value::Object(map) => {
            let here = usize::from(map.remove(setting).is_some());
            here + map
                .values_mut()
                .map(|v| take_out(v, setting))
                .sum::<usize>()
        }
        serde_json::Value::Array(list) => list.iter_mut().map(|v| take_out(v, setting)).sum(),
        _ => 0,
    }
}

#[test]
fn a_project_of_version_5_opens_with_models_at_the_time_of_the_resin() {
    let folder = folder("models-of-version-5");
    let store = MeshStore::new(folder.join("meshes"));
    let mut catalog = Catalog::new();
    scene::add_scene_kinds(&mut catalog).unwrap();
    let catalog = Arc::new(catalog);
    let mut editor = Editor::new(Arc::clone(&catalog));
    let label = Message::parse("graph.edit").unwrap();
    let model = editor
        .edit(&label, None, |t| {
            let plate = t.insert(&KindId::parse(scene::PLATE).unwrap(), ParamValues::new())?;
            let values = ParamValues::from([
                (name("plate"), Value::Ref(Some(plate))),
                (name("last"), Value::Ref(Some(plate))),
            ]);
            t.insert(&KindId::parse(scene::MODEL).unwrap(), values)
        })
        .unwrap();
    let saved = Snapshot {
        document: editor.document().clone(),
        history: editor.history().clone(),
        view: ViewState::default(),
        results: Vec::new(),
    };
    let [first, second, third, fourth] =
        ["a.vulcan", "b.vulcan", "c.vulcan", "d.vulcan"].map(|f| folder.join(f));
    save_to(&first, &saved, &store);
    let without = |from: &Path, to: &Path, entry: &str| {
        let mut archive = ZipArchive::new(File::open(from).unwrap()).unwrap();
        let mut json: serde_json::Value =
            serde_json::from_reader(archive.by_name(entry).unwrap()).unwrap();
        assert_eq!(take_out(&mut json, "exposure"), 1, "{entry}");
        rewrite(from, to, entry, Some(json));
    };
    without(&first, &second, records_json::ENTRY);
    without(&second, &third, history_json::ENTRY);
    rewrite(&third, &fourth, manifest::ENTRY, manifest(5, 5));

    let loaded = open(&fourth, &catalog, &store, &mut |_| true).unwrap();

    assert_eq!(loaded.warnings, []);
    let read = loaded.snapshot.document.object(model).unwrap();
    let none = Value::Number {
        value: 0.0,
        unit: Unit::Second,
    };
    assert_eq!(read.value(&name("exposure")), Some(&none));
    vulcan_io::recycle(&folder).unwrap();
}
