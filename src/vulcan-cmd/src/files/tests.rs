// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::scene::{IMPORT, MODEL};
use vulcan_graph::{ObjectId, ParamName, ParamValues, Value};
use vulcan_io::{WriteModel, write_models};
use vulcan_task::PoolConfig;

use super::kind;
use crate::JobState;
use crate::engine::{Engine, EngineConfig, Ran};
use crate::fixtures::{cmd, pick_printer};

/// A folder for one test, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-files-{test}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn engine(&self) -> Engine {
        pick_printer(&self.0.join("data"));
        Engine::new(EngineConfig {
            data: self.0.join("data"),
            pool: PoolConfig {
                workers: 2,
                screen_workers: 0,
            },
            memory_limit_bytes: None,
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

/// Runs a job command, pumps until its job has ended well and returns what the job said.
fn run(engine: &mut Engine, command: &str, settings: &[(&str, Value)]) -> Vec<String> {
    let settings: ParamValues = settings
        .iter()
        .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
        .collect();
    let Ran::Job(id) = engine.run(&cmd(command), &settings, None).unwrap() else {
        panic!("{command} started no job");
    };
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        engine.pump();
        let job = engine.jobs().iter().find(|job| job.id == id).unwrap();
        if job.state != JobState::Running {
            assert_eq!(job.state, JobState::Done);
            let registry = engine.session().registry();
            return job.said.iter().map(|said| registry.text(said)).collect();
        }
        assert!(Instant::now() < deadline, "the job did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Each Import step with its setting `setting`, in the order of the models' names.
fn imports(engine: &Engine, setting: &str) -> Vec<(ObjectId, Value)> {
    let document = engine.session().editor().document();
    let setting = ParamName::new(setting).unwrap();
    let model = kind(MODEL);
    let mut models: Vec<_> = document.objects_of_kind(&model).collect();
    models.sort_by_key(|model| {
        let name = model.value(&ParamName::new("name").unwrap());
        format!("{name:?}")
    });
    models
        .iter()
        .filter_map(|model| {
            let step = vulcan_graph::scene::steps_of(document, model.id())[0];
            let step = document.object(step)?;
            assert_eq!(*step.kind(), kind(IMPORT));
            Some((step.id(), step.value(&setting)?.clone()))
        })
        .collect()
}

/// A tetrahedron, or the two that share one face when `double` is set.
fn solid(double: bool) -> Mesh {
    let mut vertices = vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
    let mut faces = vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
    if double {
        vertices.push(Vec3::NEG_Z);
        faces.remove(0);
        faces.extend([[0, 1, 4], [1, 2, 4], [2, 0, 4]]);
    }
    Mesh::new(vertices, faces)
}

fn write(path: &Path, models: &[(&str, bool)]) {
    let models: Vec<WriteModel> = models
        .iter()
        .map(|&(name, double)| WriteModel {
            name: name.to_owned(),
            colour: None,
            parts: vec![(Arc::new(solid(double)), DAffine3::IDENTITY)],
        })
        .collect();
    write_models(path, &models, &mut |_| true).unwrap();
}

/// The number of triangles that each model's Import step makes.
fn triangles(engine: &mut Engine) -> Vec<usize> {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !engine.evaluator().is_settled() {
        engine.pump();
        assert!(Instant::now() < deadline, "the steps did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
    let document = engine.session().editor().document();
    imports(engine, "mesh")
        .into_iter()
        .map(|(step, _)| {
            let kind = kind(MODEL);
            let mut models = document.objects_of_kind(&kind);
            let model = models
                .find(|model| vulcan_graph::scene::steps_of(document, model.id()).contains(&step))
                .unwrap();
            let made = engine.evaluator().bodies(model.id(), Some(step)).unwrap();
            made.bodies[0].mesh.faces.len()
        })
        .collect()
}

#[test]
fn replacing_the_file_of_one_object_takes_the_object_of_its_name() {
    let folder = Folder::new("replace");
    let [first, second, other] = ["a.amf", "b.amf", "c.amf"].map(|name| folder.0.join(name));
    write(&first, &[("Left", false), ("Right", false)]);
    write(&second, &[("Left", false), ("Right", true)]);
    write(&other, &[("Top", false), ("Bottom", true)]);
    let mut engine = folder.engine();
    let paths = Value::List(vec![Value::Path(first)]);
    run(&mut engine, "file.import", &[("paths", paths)]);
    let right = imports(&engine, "mesh")[1].0;
    let replace = |path: PathBuf| {
        [
            ("step", Value::Ref(Some(right))),
            ("path", Value::Path(path)),
        ]
    };

    let said = run(&mut engine, "step.replace_file", &replace(second));
    assert_eq!(triangles(&mut engine), [4, 6]);
    assert!(said.is_empty(), "{said:?}");

    // No object of that name: everything is joined, and the status says so.
    let said = run(&mut engine, "step.replace_file", &replace(other));
    assert_eq!(triangles(&mut engine), [4, 10]);
    assert_eq!(said, ["All objects of c.amf were joined into one."]);
    engine.close().unwrap();
}

#[test]
fn an_import_says_how_many_parts_that_cut_holes_it_left_out() {
    let folder = Folder::new("holes");
    let path = folder.0.join("holes.amf");
    write(&path, &[("Box", false)]);
    let hole = r#"<volume><metadata type="slic3r.volume_type">NegativeVolume</metadata></volume>"#;
    let text = fs::read_to_string(&path).unwrap();
    let text = text.replace("</mesh>", &format!("{hole}{hole}</mesh>"));
    fs::write(&path, text).unwrap();
    let mut engine = folder.engine();

    let paths = Value::List(vec![Value::Path(path)]);
    let status = run(&mut engine, "file.import", &[("paths", paths)]);

    assert_eq!(
        status,
        ["2 parts that cut holes in holes.amf were not used."]
    );
    let said = "2 parts that cut holes were not used; settings of other slicers were not read";
    assert_eq!(
        imports(&engine, "not_read")[0].1,
        Value::Text(said.to_owned())
    );
    engine.close().unwrap();
}
