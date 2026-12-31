// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::eval::{MeshSource, StepState};
use vulcan_graph::project::{LoadWarning, Snapshot, save};
use vulcan_graph::scene::{GROUP, IMPORT, MODEL, PLACE};
use vulcan_graph::{GestureId, KindId, ObjectId, ParamName, ParamValues, Value, built_in_name};
use vulcan_io::{MeshStore, WriteModel, write_models, write_stl};
use vulcan_task::{PoolConfig, Queue};

use super::{Engine, EngineConfig, Ran};
use crate::fixtures::{cmd, pick_printer};
use crate::{JobId, JobState};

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
        self.engine_holding(None)
    }

    /// An engine that keeps results up to `memory_limit_bytes` of meshes in memory.
    fn engine_holding(&self, memory_limit_bytes: Option<u64>) -> Engine {
        pick_printer(&self.0.join("data"));
        Engine::new(EngineConfig {
            data: self.0.join("data"),
            pool: PoolConfig {
                workers: 2,
                screen_workers: 0,
            },
            memory_limit_bytes,
            mods: Vec::new(),
            steps: Vec::new(),
            pictures: None,
        })
        .unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_io::recycle(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

/// Writes a tetrahedron to `path`.
fn solid(path: &Path) {
    solid_of(path, 10.0);
}

/// Writes a tetrahedron with edges of `edge_mm` millimetres along the axes to `path`.
fn solid_of(path: &Path, edge_mm: f32) {
    let corner = |axis: Vec3| axis * edge_mm;
    let mesh = Mesh::new(
        vec![
            Vec3::ZERO,
            corner(Vec3::X),
            corner(Vec3::Y),
            corner(Vec3::Z),
        ],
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
    start(engine, "file.import", "paths", Value::List(paths))
}

/// Pumps until the result of a job is held.
fn hold(engine: &mut Engine) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !engine.jobs.holds_results() {
        engine.pump();
        assert!(Instant::now() < deadline, "the job did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Pumps until the job has ended.
fn finish(engine: &mut Engine, id: JobId) {
    let deadline = Instant::now() + Duration::from_secs(300);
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
fn a_broken_file_beside_a_good_one_is_named() {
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
    assert!(said.ends_with("safe in the recovery copy."), "{said}");
    engine.close().unwrap();
}

#[test]
fn a_save_asked_for_during_a_first_save_as_writes_the_new_file() {
    let folder = Folder::new("save-twice");
    let [old, new] = ["old.vulcan", "new.vulcan"].map(|name| folder.0.join(name));
    let mut engine = folder.engine();
    let job = start(&mut engine, "file.save_as", "path", Value::Path(old));
    finish(&mut engine, job);

    let first = start(
        &mut engine,
        "file.save_as",
        "path",
        Value::Path(new.clone()),
    );
    let Ran::Job(second) = engine
        .run(&cmd("file.save"), &ParamValues::new(), None)
        .unwrap()
    else {
        panic!("a save starts a job");
    };
    finish(&mut engine, first);
    finish(&mut engine, second);

    assert_eq!(engine.session().path(), Some(new.as_path()));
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
    assert_eq!(state(&engine, id), JobState::Cancelled);
    engine.close().unwrap();
}

/// Writes a 3MF file with two tetrahedra, the second 20 mm along x from the first.
fn two_solids(path: &Path) {
    let part = |name: &str, x_mm: f64| {
        let mesh = Mesh::new(
            vec![Vec3::ZERO, Vec3::X * 10.0, Vec3::Y * 10.0, Vec3::Z * 10.0],
            vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        );
        WriteModel {
            name: name.to_owned(),
            colour: None,
            parts: vec![(mesh.into(), DAffine3::from_translation(DVec3::X * x_mm))],
        }
    };
    let models = [part("left", 0.0), part("right", 20.0)];
    write_models(path, &models, &mut |_| true).unwrap();
}

/// The values of the setting `setting` on the objects of the kind `kind`.
fn settings_of(engine: &Engine, kind: &str, setting: &str) -> Vec<Value> {
    let kind = KindId::parse(kind).unwrap();
    let setting = ParamName::new(setting).unwrap();
    engine
        .session()
        .editor()
        .document()
        .objects_of_kind(&kind)
        .filter_map(|object| object.value(&setting).cloned())
        .collect()
}

#[test]
fn a_file_with_two_objects_becomes_a_group_in_one_entry() {
    let folder = Folder::new("two-objects");
    let path = folder.0.join("pair.3mf");
    two_solids(&path);
    let mut engine = folder.engine();

    let id = import(&mut engine, &[path]);
    finish(&mut engine, id);

    assert_eq!(engine.session().editor().history().undo_len(), 1);
    assert_eq!(models(&engine), 2);
    assert_eq!(
        settings_of(&engine, GROUP, "name"),
        [Value::Text("pair".to_owned())]
    );
    // The box of the file is 30 by 10 by 10 mm, on the middle of the plate.
    assert_eq!(
        settings_of(&engine, GROUP, "pivot"),
        [Value::Point3(DVec3::new(142.75, 107.0, 5.0))]
    );
    let moves = settings_of(&engine, PLACE, "move");
    assert_eq!(moves.len(), 2);
    assert_eq!(moves[0], moves[1]);
    engine.close().unwrap();
}

#[test]
fn a_cancelled_import_leaves_no_mesh() {
    let folder = Folder::new("cancelled-import");
    let path = folder.0.join("a.stl");
    solid(&path);
    // The mesh that the file gives, as another run reads it.
    let other = Folder::new("cancelled-import-other");
    let mut engine = other.engine();
    let id = import(&mut engine, std::slice::from_ref(&path));
    finish(&mut engine, id);
    let Some(Value::Mesh(hash)) = settings_of(&engine, IMPORT, "mesh").pop() else {
        panic!("the import names its mesh");
    };
    engine.close().unwrap();

    let mut engine = folder.engine();
    let id = import(&mut engine, &[path]);
    engine
        .run(&cmd("file.new"), &ParamValues::new(), None)
        .unwrap();
    finish(&mut engine, id);

    assert_eq!(state(&engine, id), JobState::Cancelled);
    assert!(!engine.meshes.has(hash));
    engine.close().unwrap();
}

fn state(engine: &Engine, id: JobId) -> JobState {
    let job = engine.jobs().iter().find(|job| job.id == id);
    job.expect("the job is listed").state.clone()
}

#[test]
fn of_two_projects_opened_in_a_row_the_second_opens() {
    let folder = Folder::new("open-twice");
    let mut engine = folder.engine();
    let paths = ["first.vulcan", "second.vulcan"].map(|name| folder.0.join(name));
    for path in &paths {
        let job = start(
            &mut engine,
            "file.save_as",
            "path",
            Value::Path(path.clone()),
        );
        finish(&mut engine, job);
    }

    let jobs = paths
        .clone()
        .map(|path| start(&mut engine, "file.open", "path", Value::Path(path)));
    for job in jobs {
        finish(&mut engine, job);
    }

    assert_eq!(engine.session().path(), Some(paths[1].as_path()));
    assert_eq!(state(&engine, jobs[0]), JobState::Cancelled);
    assert_eq!(state(&engine, jobs[1]), JobState::Done);
    engine.close().unwrap();
}

#[test]
fn a_held_open_gives_way_to_a_newer_one() {
    let folder = Folder::new("open-held");
    let mut engine = folder.engine();
    let paths = ["first.vulcan", "second.vulcan"].map(|name| folder.0.join(name));
    for path in &paths {
        let job = start(
            &mut engine,
            "file.save_as",
            "path",
            Value::Path(path.clone()),
        );
        finish(&mut engine, job);
    }

    engine.hold_results(true);
    let jobs = paths.clone().map(|path| {
        let job = start(&mut engine, "file.open", "path", Value::Path(path));
        hold(&mut engine);
        job
    });
    engine.hold_results(false);
    engine.pump();

    assert_eq!(engine.session().path(), Some(paths[1].as_path()));
    assert_eq!(state(&engine, jobs[0]), JobState::Cancelled);
    assert_eq!(state(&engine, jobs[1]), JobState::Done);
    engine.close().unwrap();
}

#[test]
fn a_recovery_that_cannot_read_a_mesh_fails_and_keeps_the_run() {
    let folder = Folder::new("unreadable");
    let path = folder.0.join("a.stl");
    solid(&path);
    let mut engine = folder.engine();
    let id = import(&mut engine, &[path]);
    finish(&mut engine, id);
    assert!(engine.close_keeping_changes().unwrap());
    // A folder where the mesh file was: it exists and reading it fails.
    let meshes = folder.0.join("data/recovery/slot-0/meshes");
    let mesh = fs::read_dir(meshes)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    vulcan_io::recycle(&mesh).unwrap();
    fs::create_dir(&mesh).unwrap();
    let mut engine = folder.engine();
    let run = engine.crashed()[0].id.clone();

    let id = start(&mut engine, "file.recover", "run", Value::Text(run));
    finish(&mut engine, id);

    assert!(matches!(state(&engine, id), JobState::Failed(_)));
    assert_eq!(models(&engine), 0);
    engine.close().unwrap();
    assert_eq!(folder.engine().crashed().len(), 1);
}

#[test]
fn a_project_saved_by_a_relative_path_is_remembered_by_its_full_path() {
    // Tests run in the folder of their crate.
    let relative = format!("../../temp/vulcan-engine-relative-{}", std::process::id());
    let folder = Folder(PathBuf::from(relative));
    fs::create_dir_all(&folder.0).unwrap();
    let target = folder.0.join("kit.vulcan");
    let mut engine = folder.engine();

    let id = start(
        &mut engine,
        "file.save_as",
        "path",
        Value::Path(target.clone()),
    );
    finish(&mut engine, id);

    let full = std::path::absolute(&target).unwrap();
    assert!(full.is_absolute() && full.exists());
    assert_eq!(engine.session().path(), Some(full.as_path()));
    engine.close().unwrap();
}

/// Pumps until the problems hold, or no longer hold, a failed recovery copy.
fn wait_for_copy_problem(engine: &mut Engine, wanted: bool) {
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        engine.pump();
        let registry = engine.session().registry();
        let failed = engine.problems().iter().any(|problem| {
            let text = registry.text(&problem.text);
            text.starts_with("Could not save the recovery copy")
        });
        if failed == wanted {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the copy problem stayed {failed}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Puts a folder where the manifest of the first working folder is, so that no recovery copy can
/// be written, and returns the manifest's path and where it went.
fn block_recovery_copy(folder: &Folder) -> (PathBuf, PathBuf) {
    let manifest = folder.0.join("data/recovery/slot-0/run.json");
    let aside = folder.0.join("run.json");
    let deadline = Instant::now() + Duration::from_secs(300);
    // An autosave under way may hold the manifest.
    while fs::rename(&manifest, &aside).is_err() {
        assert!(Instant::now() < deadline, "the manifest did not move");
        std::thread::sleep(Duration::from_millis(5));
    }
    fs::create_dir(&manifest).unwrap();
    (manifest, aside)
}

#[test]
fn a_failed_recovery_copy_is_written_at_the_next_command() {
    let folder = Folder::new("copy-retry");
    let mut engine = folder.engine();
    let (manifest, aside) = block_recovery_copy(&folder);
    run(&mut engine, "file.new", &[]).unwrap();
    wait_for_copy_problem(&mut engine, true);

    vulcan_io::recycle(&manifest).unwrap();
    fs::rename(&aside, &manifest).unwrap();
    // A command that changes nothing the copy holds.
    let nothing = [("objects", Value::RefList(Default::default()))];
    run(&mut engine, "select.set", &nothing).unwrap();

    wait_for_copy_problem(&mut engine, false);
    engine.close().unwrap();
}

#[test]
fn a_save_that_fails_at_close_promises_no_recovery_copy_that_was_not_written() {
    let folder = Folder::new("no-promise");
    let path = folder.0.join("a.stl");
    solid(&path);
    let mut engine = folder.engine();
    let id = import(&mut engine, &[path]);
    finish(&mut engine, id);
    block_recovery_copy(&folder);

    let target = folder.0.join("missing").join("a.vulcan");
    start(&mut engine, "file.save_as", "path", Value::Path(target));
    let said = engine.close().unwrap_err().to_string();

    assert!(said.starts_with("Could not save: "), "{said}");
    assert!(!said.contains("recovery copy"), "{said}");
}

/// Closing neither waits for an autosave that cannot run nor fails over a file that is still open
/// in the working folder, which Windows then refuses to move.
#[test]
fn closing_does_not_hang_or_fail_on_a_busy_working_folder() {
    let folder = Folder::new("busy-close");
    let mut engine = folder.engine();
    let (release, released) = mpsc::channel::<()>();
    let released = Arc::new(Mutex::new(released));
    let blocked: Vec<_> = (0..2)
        .map(|_| {
            let released = Arc::clone(&released);
            engine
                .pool()
                .submit(Queue::Background, "test.block", move |_| {
                    released.lock().unwrap().recv().ok();
                })
        })
        .collect();
    // A new project, whose autosave waits behind the blocked workers.
    run(&mut engine, "file.new", &[]).unwrap();
    let inside = folder.0.join("data/recovery/slot-0/meshes/held");
    fs::write(&inside, "held").unwrap();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    let held_inside = options.open(&inside).unwrap();

    let (done, closed) = mpsc::channel();
    std::thread::spawn(move || done.send(engine.close().map_err(|error| error.to_string())));
    let closed = closed.recv_timeout(Duration::from_secs(20));
    drop((release, held_inside, blocked));

    assert_eq!(closed, Ok(Ok(())));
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

/// Pumps until the steps are worked out.
fn settle(engine: &mut Engine) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !engine.is_settled() {
        engine.pump();
        assert!(Instant::now() < deadline, "the steps did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The first model and its Import step.
fn imported(engine: &Engine) -> (ObjectId, ObjectId) {
    let document = engine.session().editor().document();
    let kind = KindId::parse(MODEL).unwrap();
    let model = document.objects_of_kind(&kind).next().unwrap().id();
    (model, vulcan_graph::scene::steps_of(document, model)[0])
}

#[test]
fn a_missing_mesh_shows_nothing_of_the_project_before_and_its_file_repairs_it() {
    let folder = Folder::new("missing");
    let (first, second) = (folder.0.join("a.stl"), folder.0.join("b.stl"));
    solid(&first);
    solid_of(&second, 20.0);
    // A project of the second file whose mesh did not reach the project file.
    let broken = folder.0.join("broken.vulcan");
    let other = Folder::new("missing-other");
    let mut engine = other.engine();
    let job = import(&mut engine, std::slice::from_ref(&second));
    finish(&mut engine, job);
    let session = engine.session();
    let snapshot = Snapshot {
        document: session.editor().document().clone(),
        history: session.editor().history().clone(),
        view: session.view_state().clone(),
        results: Vec::new(),
    };
    let none = MeshStore::new(folder.0.join("none"));
    save(&broken, &snapshot, &none, &mut |_| true).unwrap();
    engine.close().unwrap();

    let mut engine = folder.engine();
    let job = import(&mut engine, &[first]);
    finish(&mut engine, job);
    settle(&mut engine);
    let open = [
        ("path", Value::Path(broken)),
        ("discard", Value::Bool(true)),
    ];
    run(&mut engine, "file.open", &open).unwrap();
    let job = engine.jobs().iter().last().unwrap().id;
    finish(&mut engine, job);
    settle(&mut engine);
    let (model, step) = imported(&engine);
    assert!(engine.evaluator().drawn(model).is_none());
    assert!(!engine.session().editor().is_modified());
    let missing = |engine: &Engine| {
        let warnings = engine.session().load_warnings().iter();
        warnings
            .filter(|warning| matches!(warning, LoadWarning::MeshMissing(_)))
            .count()
    };
    assert_eq!(missing(&engine), 1);

    let replace = [
        ("step", Value::Ref(Some(step))),
        ("path", Value::Path(second)),
    ];
    run(&mut engine, "step.replace_file", &replace).unwrap();
    let job = engine.jobs().iter().last().unwrap().id;
    finish(&mut engine, job);
    settle(&mut engine);
    assert_eq!(
        engine.evaluator().state(model, step).state,
        StepState::Ready
    );
    assert!(engine.evaluator().drawn(model).is_some());
    assert_eq!(missing(&engine), 0);
    // The project file lacks the mesh until the next save.
    assert!(engine.session().editor().is_modified());
    engine.close().unwrap();
}

#[test]
fn an_empty_plate_name_is_refused() {
    let folder = Folder::new("plate");
    let mut engine = folder.engine();
    let kind = KindId::parse(vulcan_graph::scene::PLATE).unwrap();
    let name = ParamName::new("name").unwrap();
    let plate = |engine: &Engine| {
        let document = engine.session().editor().document();
        let plate = document.objects_of_kind(&kind).next().unwrap();
        (plate.id(), plate.value(&name).cloned())
    };
    let (id, before) = plate(&engine);
    let settings = [
        ("objects", Value::RefList(vec![id])),
        ("name", Value::Text("name".to_owned())),
        ("value", Value::Text(String::new())),
    ];
    let refused = run(&mut engine, "object.set", &settings).unwrap_err();
    assert!(refused.contains("name_empty"), "{refused}");
    assert_eq!(plate(&engine).1, before);
}

#[test]
fn refusals_say_what_is_wrong() {
    let folder = Folder::new("refusals");
    let path = folder.0.join("a.stl");
    solid(&path);
    let mut engine = folder.engine();
    let job = import(&mut engine, &[path.clone(), path]);
    finish(&mut engine, job);
    let document = engine.session().editor().document();
    let ids = |kind: &str| -> Vec<ObjectId> {
        let kind = KindId::parse(kind).unwrap();
        document
            .objects_of_kind(&kind)
            .map(|object| object.id())
            .collect()
    };
    let (models, plates) = (ids(MODEL), ids(vulcan_graph::scene::PLATE));
    let other = vulcan_graph::scene::steps_of(document, models[1])[0];
    let refused = |engine: &mut Engine, command: &str, settings: &[(&str, Value)]| {
        let settings: ParamValues = settings
            .iter()
            .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
            .collect();
        let error = engine.run(&cmd(command), &settings, None).unwrap_err();
        engine.session().registry().text(&error.message())
    };

    let add = [
        ("model", Value::Ref(Some(models[0]))),
        ("kind", Value::Text("step.place".to_owned())),
        ("after", Value::Ref(Some(other))),
    ];
    assert_eq!(
        refused(&mut engine, "step.add", &add),
        "That step is not part of this model."
    );
    let target = Value::Path(folder.0.join("out.stl"));
    let plate = [("path", target.clone()), ("models", Value::RefList(plates))];
    assert_eq!(
        refused(&mut engine, "file.export", &plate),
        "Only models and groups can be exported."
    );
    let both = [
        ("path", target),
        ("models", Value::RefList(models.clone())),
        ("step", Value::Ref(Some(other))),
    ];
    assert_eq!(
        refused(&mut engine, "file.export", &both),
        "A step can be exported only with the one model it belongs to."
    );
    let colour = [
        ("step", Value::Ref(Some(other))),
        ("colour", Value::Text("red".to_owned())),
    ];
    assert_eq!(
        refused(&mut engine, "step.set_colour", &colour),
        "A colour is written as #rrggbb."
    );
    engine.close().unwrap();
}

#[test]
fn a_dropped_result_is_read_by_the_export_job() {
    let folder = Folder::new("export-dropped");
    let path = folder.0.join("a.stl");
    solid(&path);
    let mut engine = folder.engine_holding(Some(0));
    let job = import(&mut engine, &[path]);
    finish(&mut engine, job);
    settle(&mut engine);
    // A hidden model's result is not held for the view, so it is dropped and written.
    let (model, _) = imported(&engine);
    let hide = [
        ("objects", Value::RefList(vec![model])),
        ("name", Value::Text("visible".to_owned())),
        ("value", Value::Bool(false)),
    ];
    run(&mut engine, "object.set", &hide).unwrap();
    settle(&mut engine);
    let Some(Value::Mesh(hash)) = settings_of(&engine, IMPORT, "mesh").pop() else {
        panic!("the import names its mesh");
    };
    let file = engine.meshes.file(hash);
    let aside = folder.0.join("aside.mesh");
    fs::rename(&file, &aside).unwrap();
    let deadline = Instant::now() + Duration::from_secs(300);
    while engine.meshes.get(hash).is_ok() {
        assert!(Instant::now() < deadline, "the mesh stayed in memory");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (release, released) = mpsc::channel::<()>();
    let released = Arc::new(Mutex::new(released));
    let blocked: Vec<_> = (0..2)
        .map(|_| {
            let released = Arc::clone(&released);
            engine
                .pool()
                .submit(Queue::Background, "test.block", move |_| {
                    released.lock().unwrap().recv().ok();
                })
        })
        .collect();

    // The command goes through while the mesh cannot be read; the job reads it.
    let target = folder.0.join("out.stl");
    let settings = ParamValues::from([
        (ParamName::new("path").unwrap(), Value::Path(target.clone())),
        (
            ParamName::new("models").unwrap(),
            Value::RefList(vec![model]),
        ),
    ]);
    let ran = engine.run(&cmd("file.export"), &settings, None);
    fs::rename(&aside, &file).unwrap();
    drop(release);
    let Ran::Job(job) = ran.unwrap() else {
        panic!("an export starts a job");
    };
    finish(&mut engine, job);
    drop(blocked);

    assert_eq!(state(&engine, job), JobState::Done);
    assert!(target.exists());
    engine.close().unwrap();
}

#[test]
fn a_mesh_that_was_dropped_needs_no_new_facts() {
    let folder = Folder::new("dropped-mesh");
    let engine = folder.engine();
    let mesh = Arc::new(Mesh::new(vec![Vec3::X, Vec3::Y, Vec3::Z], vec![[0, 1, 2]]));
    let hash = mesh.hash();
    let deadline = Instant::now() + Duration::from_secs(300);
    while engine.mesh_facts(&mesh).is_none() {
        assert!(Instant::now() < deadline, "the mesh was not read");
        engine.facts.take_ended();
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(mesh);
    let found = engine.facts.of(&engine.pool, &MeshSource::Stored(hash));
    assert!(found.facts().is_some());
}

#[test]
fn an_import_that_ends_during_a_drag_leaves_one_entry() {
    let folder = Folder::new("held-import");
    let mut engine = folder.engine();
    let (first, second) = (folder.0.join("a.stl"), folder.0.join("b.stl"));
    solid(&first);
    solid(&second);
    let id = import(&mut engine, &[first]);
    finish(&mut engine, id);
    let kind = KindId::parse(MODEL).unwrap();
    let document = engine.session().editor().document();
    let model = document.objects_of_kind(&kind).next().unwrap().id();
    let before = engine.session().editor().history().entries().count();
    let gesture = GestureId::fresh();
    let drag = |engine: &mut Engine, x: f64| {
        let settings = ParamValues::from([
            (built_in_name("objects"), Value::RefList(vec![model])),
            (built_in_name("by"), Value::Point3(DVec3::new(x, 0.0, 0.0))),
        ]);
        engine
            .run(&cmd("object.move"), &settings, Some(gesture))
            .unwrap();
    };

    drag(&mut engine, 1.0);
    engine.hold_results(true);
    let id = import(&mut engine, &[second]);
    hold(&mut engine);
    assert_eq!(state(&engine, id), JobState::Running);
    assert_eq!(models(&engine), 1);
    drag(&mut engine, 2.0);
    engine.hold_results(false);
    engine.pump();
    assert_eq!(state(&engine, id), JobState::Done);

    assert_eq!(models(&engine), 2);
    let entries = engine.session().editor().history().entries().count() - before;
    assert_eq!(entries, 2);
    engine.close().unwrap();
}
