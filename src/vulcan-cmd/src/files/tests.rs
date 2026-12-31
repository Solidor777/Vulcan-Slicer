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
    while !engine.is_settled() {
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

/// The width of the one imported model along x in millimetres.
fn width(engine: &mut Engine) -> f32 {
    triangles(engine);
    let step = imports(engine, "mesh")[0].0;
    let document = engine.session().editor().document();
    let model = document
        .objects_of_kind(&kind(MODEL))
        .find(|model| vulcan_graph::scene::steps_of(document, model.id()).contains(&step))
        .unwrap()
        .id();
    let made = engine.evaluator().bodies(model, Some(step)).unwrap();
    let bounds = made.bodies[0].mesh.bounds().unwrap();
    bounds.size().x as f32
}

/// Imports `path` with inches as the unit of a file that states none, and returns the width of
/// what came in.
fn width_in_inches(folder: &Folder, path: PathBuf) -> f32 {
    let mut engine = folder.engine();
    let paths = Value::List(vec![Value::Path(path)]);
    let unit = Value::Choice("inch".to_owned());
    run(
        &mut engine,
        "file.import",
        &[("paths", paths), ("unit", unit)],
    );
    let width = width(&mut engine);
    engine.close().unwrap();
    width
}

/// Zips the one entry of a 3MF file without compression.
fn stored_zip(name: &str, data: &[u8]) -> Vec<u8> {
    let crc = !data.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    });
    let size = data.len() as u32;
    // The version, flags, method, time and date, then what the two headers share.
    let mut shared = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    for value in [crc, size, size] {
        shared.extend(value.to_le_bytes());
    }
    shared.extend((name.len() as u16).to_le_bytes());
    shared.extend([0, 0]);
    let mut zip = [b"PK\x03\x04".as_slice(), &shared, name.as_bytes(), data].concat();
    let directory = zip.len() as u32;
    // The made-by version, then comment length, disk, attributes and the entry's offset.
    zip.extend(
        [
            b"PK\x01\x02\x14\0".as_slice(),
            &shared,
            &[0; 14],
            name.as_bytes(),
        ]
        .concat(),
    );
    let length = zip.len() as u32 - directory;
    zip.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    zip.extend(length.to_le_bytes());
    zip.extend(directory.to_le_bytes());
    zip.extend([0, 0]);
    zip
}

#[test]
fn an_inch_file_comes_in_at_its_size() {
    let folder = Folder::new("inch");
    let path = folder.0.join("cube.stl");
    let corners = |i: usize| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32);
    let faces = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let cube = WriteModel {
        name: "Cube".to_owned(),
        colour: None,
        parts: vec![(
            Arc::new(Mesh::new((0..8).map(corners).collect(), faces)),
            DAffine3::IDENTITY,
        )],
    };
    write_models(&path, &[cube], &mut |_| true).unwrap();

    let width = width_in_inches(&folder, path);

    assert!((width - 25.4).abs() < 1e-4, "{width}");
}

#[test]
fn a_file_that_states_its_unit_is_left_alone() {
    let folder = Folder::new("stated");
    let path = folder.0.join("solid.3mf");
    let mesh = solid(false);
    let corners: String = mesh
        .vertices
        .iter()
        .map(|v| format!(r#"<vertex x="{}" y="{}" z="{}"/>"#, v.x, v.y, v.z))
        .collect();
    let faces: String = mesh
        .faces
        .iter()
        .map(|[a, b, c]| format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#))
        .collect();
    let model = format!(
        r#"<model unit="centimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources><object id="1"><mesh><vertices>{corners}</vertices><triangles>{faces}</triangles></mesh></object></resources><build><item objectid="1"/></build></model>"#
    );
    fs::write(&path, stored_zip("3D/3dmodel.model", model.as_bytes())).unwrap();

    let width = width_in_inches(&folder, path);

    assert!((width - 10.0).abs() < 1e-4, "{width}");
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
