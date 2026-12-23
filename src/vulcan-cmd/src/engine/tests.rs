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
