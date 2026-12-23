// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::scene::MODEL;
use vulcan_graph::{KindId, ParamName, ParamValues, Value};
use vulcan_io::write_stl;
use vulcan_task::PoolConfig;

use super::{Engine, EngineConfig, Ran};
use crate::fixtures::cmd;
use crate::{JobId, JobState, recycle};

/// A folder for one test, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-engine-{test}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn engine(&self) -> Engine {
        Engine::new(EngineConfig {
            data: self.0.join("data"),
            pool: PoolConfig {
                workers: 2,
                screen_workers: 0,
            },
            memory_limit_bytes: None,
            mods: Vec::new(),
            steps: Vec::new(),
        })
        .unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        recycle(&self.0);
    }
}

/// Writes a tetrahedron to `path`.
fn solid(path: &Path) {
    let mesh = Mesh::new(
        vec![Vec3::ZERO, Vec3::X * 10.0, Vec3::Y * 10.0, Vec3::Z * 10.0],
        vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    );
    write_stl(path, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
}

fn start(engine: &mut Engine, command: &str, setting: &str, value: Value) -> JobId {
    let settings = ParamValues::from([(ParamName::new(setting).unwrap(), value)]);
    match engine.run(&cmd(command), &settings, None).unwrap() {
        Ran::Job(id) => id,
        Ran::Done => panic!("{command} started no job"),
    }
}

fn import(engine: &mut Engine, paths: &[PathBuf]) -> JobId {
    let paths = paths.iter().cloned().map(Value::Path).collect();
    start(engine, "file.import_stl", "paths", Value::List(paths))
}

/// Pumps until the job has ended.
fn finish(engine: &mut Engine, id: JobId) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        engine.pump();
        let running = engine
            .jobs()
            .iter()
            .any(|job| job.id == id && job.state == JobState::Running);
        if !running {
            return;
        }
        assert!(Instant::now() < deadline, "the job did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn models(engine: &Engine) -> usize {
    let kind = KindId::parse(MODEL).unwrap();
    engine
        .session()
        .editor()
        .document()
        .objects_of_kind(&kind)
        .count()
}

#[test]
fn one_broken_file_of_three_is_named_and_two_come_in_as_one_entry() {
    let folder = Folder::new("import");
    let paths = ["a.stl", "broken.stl", "c.stl"].map(|name| folder.0.join(name));
    solid(&paths[0]);
    fs::write(&paths[1], "not a mesh").unwrap();
    solid(&paths[2]);
    let mut engine = folder.engine();

    let id = import(&mut engine, &paths);
    finish(&mut engine, id);

    assert_eq!(models(&engine), 2);
    assert_eq!(engine.session().editor().history().undo_len(), 1);
    assert_eq!(engine.session().selection().len(), 2);
    let registry = engine.session().registry();
    let problems: Vec<String> = engine
        .problems()
        .iter()
        .map(|problem| registry.text(&problem.text))
        .collect();
    assert!(
        matches!(&problems[..], [only] if only.contains("broken.stl")),
        "{problems:?}"
    );
    engine.close().unwrap();
}

#[test]
fn a_save_into_a_missing_folder_leaves_the_project_changed() {
    let folder = Folder::new("save");
    let path = folder.0.join("a.stl");
    solid(&path);
    let mut engine = folder.engine();
    let id = import(&mut engine, &[path]);
    finish(&mut engine, id);

    let target = folder.0.join("missing").join("a.vulcan");
    let id = start(&mut engine, "file.save_as", "path", Value::Path(target));
    finish(&mut engine, id);

    assert!(engine.session().editor().is_modified());
    assert_eq!(engine.session().path(), None);
    let job = engine.jobs().iter().find(|job| job.id == id).unwrap();
    let JobState::Failed(why) = &job.state else {
        panic!("{:?}", job.state);
    };
    let said = engine.session().registry().text(why);
    assert!(said.starts_with("Could not save: "), "{said}");
    engine.close().unwrap();
}

#[test]
fn an_import_that_ends_after_new_changes_nothing() {
    let folder = Folder::new("stale");
    let path = folder.0.join("a.stl");
    solid(&path);
    let mut engine = folder.engine();

    let id = import(&mut engine, &[path]);
    engine
        .run(&cmd("file.new"), &ParamValues::new(), None)
        .unwrap();
    finish(&mut engine, id);

    assert_eq!(models(&engine), 0);
    assert!(!engine.session().editor().is_modified());
    engine.close().unwrap();
}

fn run(engine: &mut Engine, command: &str, settings: &[(&str, Value)]) -> Result<(), String> {
    let settings: ParamValues = settings
        .iter()
        .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
        .collect();
    engine
        .run(&cmd(command), &settings, None)
        .map(|_| ())
        .map_err(|error| format!("{error:?}"))
}

#[test]
fn the_view_comes_back_with_the_project() {
    let folder = Folder::new("view");
    let stl = folder.0.join("solid.stl");
    let project = folder.0.join("kit.vulcan");
    solid(&stl);
    let mut engine = folder.engine();
    let job = import(&mut engine, &[stl]);
    finish(&mut engine, job);
    let document = engine.session().editor().document();
    let model = document
        .objects_of_kind(&KindId::parse(MODEL).unwrap())
        .next()
        .unwrap()
        .id();
    let steps = vulcan_graph::scene::steps_of(document, model);
    let folded = [
        ("steps", Value::RefList(steps.clone())),
        ("name", Value::Text("Fold".to_owned())),
    ];
    run(&mut engine, "graph.fold", &folded).unwrap();
    let entry = engine.session().editor().history().current();
    let job = start(
        &mut engine,
        "file.save_as",
        "path",
        Value::Path(project.clone()),
    );
    finish(&mut engine, job);

    let document = engine.session().editor().document();
    let fold = document
        .objects_of_kind(&KindId::parse(vulcan_graph::scene::FOLD).unwrap())
        .next()
        .unwrap()
        .id();
    let show = [
        ("model", Value::Ref(Some(model))),
        ("step", Value::Ref(Some(steps[0]))),
    ];
    run(&mut engine, "step.show", &show).unwrap();
    let camera = [
        ("camera", Value::Choice("top".to_owned())),
        ("eye", Value::Point3(glam::DVec3::new(1.0, 2.0, 900.0))),
        ("target", Value::Point3(glam::DVec3::new(1.0, 2.0, 0.0))),
        ("up", Value::Point3(glam::DVec3::Y)),
        ("pivot", Value::Point3(glam::DVec3::new(1.0, 2.0, 0.0))),
        ("projection", Value::Choice("orthographic".to_owned())),
    ];
    run(&mut engine, "camera.set", &camera).unwrap();
    let open = [
        ("fold", Value::Ref(Some(fold))),
        ("open", Value::Bool(true)),
    ];
    run(&mut engine, "graph.open_fold", &open).unwrap();
    assert_eq!(engine.session().editor().history().current(), entry);
    assert!(!engine.session().editor().is_modified());

    let seen = engine.session().view_state().clone();
    assert_eq!(seen.shown.get(&model), Some(&steps[0]));
    assert!(seen.open_folds.contains(&fold));
    assert_eq!(seen.cameras.len(), 1);
    let job = start(
        &mut engine,
        "file.save",
        "path",
        Value::Path(project.clone()),
    );
    finish(&mut engine, job);
    run(&mut engine, "file.new", &[]).unwrap();
    assert_ne!(engine.session().view_state(), &seen);
    let job = start(&mut engine, "file.open", "path", Value::Path(project));
    finish(&mut engine, job);
    assert_eq!(engine.session().view_state(), &seen);
}

#[test]
fn a_plate_size_of_zero_is_refused() {
    let folder = Folder::new("plate");
    let mut engine = folder.engine();
    let kind = KindId::parse(vulcan_graph::scene::PLATE).unwrap();
    let size = ParamName::new("size").unwrap();
    let plate = |engine: &Engine| {
        let document = engine.session().editor().document();
        let plate = document.objects_of_kind(&kind).next().unwrap();
        (plate.id(), plate.value(&size).cloned())
    };
    let (id, before) = plate(&engine);
    let settings = [
        ("objects", Value::RefList(vec![id])),
        ("name", Value::Text("size".to_owned())),
        ("value", Value::Point3(glam::DVec3::new(0.0, 200.0, 300.0))),
    ];
    let refused = run(&mut engine, "object.set", &settings).unwrap_err();
    assert!(refused.contains("plate_size"), "{refused}");
    assert_eq!(plate(&engine).1, before);
}
