// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use serde_json::{Value as Json, json};
use vulcan_geom::Mesh;
use vulcan_graph::scene::{self, MODEL, PLATE};
use vulcan_graph::{KindId, ObjectId, ParamName, ParamValues, Value};
use vulcan_io::write_stl;
use vulcan_profile::{Kind, MachineValues, Profile};
use vulcan_task::PoolConfig;

use crate::control::json::request_from_json;
use crate::control::{ControlAnswer, PendingCall};
use crate::engine::{Engine, EngineConfig};
use crate::fixtures::{cmd, pick_printer};
use crate::slice::{PlatePictures, SliceState};
use crate::{FixAct, JobState, Problem, plate};

/// A folder for one test, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_io::recycle(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

/// An engine with one imported box of 10 mm. The fields drop in this order, so the engine has
/// let go of the folder when it is recycled.
struct Scene {
    engine: Engine,
    _folder: Folder,
}

impl Scene {
    /// A scene whose box, in the file called `name`, has its triangles changed by `change`.
    fn new(test: &str, name: &str, change: impl FnOnce(&mut Vec<[u32; 3]>)) -> Scene {
        Scene::drawn(test, name, change, None)
    }

    /// The same, in an engine that draws the pictures of print files with `pictures`.
    fn drawn(
        test: &str,
        name: &str,
        change: impl FnOnce(&mut Vec<[u32; 3]>),
        pictures: Option<Arc<dyn PlatePictures>>,
    ) -> Scene {
        let folder = format!("vulcan-problems-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("{name}.stl"));
        let corners = (0..8)
            .map(|corner: u32| {
                let side = |bit: u32| if corner & bit == 0 { 0.0 } else { 10.0 };
                Vec3::new(side(1), side(2), side(4))
            })
            .collect();
        let faces = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let mut triangles: Vec<[u32; 3]> = faces
            .into_iter()
            .flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]])
            .collect();
        change(&mut triangles);
        let mesh = Mesh::new(corners, triangles);
        write_stl(&path, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
        pick_printer(&folder.join("data"));
        let engine = Engine::new(EngineConfig {
            data: folder.join("data"),
            pool: PoolConfig {
                workers: 2,
                screen_workers: 0,
            },
            memory_limit_bytes: None,
            mods: Vec::new(),
            steps: Vec::new(),
            pictures,
        })
        .unwrap();
        let mut scene = Scene {
            engine,
            _folder: Folder(folder),
        };
        let paths = Value::List(vec![Value::Path(path)]);
        scene.run("file.import", &[("paths", paths)]);
        scene
    }

    /// Runs a command and waits for its job, the steps and the facts of the meshes.
    fn run(&mut self, command: &str, settings: &[(&str, Value)]) {
        let settings: ParamValues = settings
            .iter()
            .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
            .collect();
        self.engine.run(&cmd(command), &settings, None).unwrap();
        self.settle();
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.engine.pump();
            let running = self
                .engine
                .jobs()
                .iter()
                .any(|job| job.state == JobState::Running);
            if !running && self.engine.is_settled() {
                return;
            }
            assert!(Instant::now() < deadline, "the work did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Slices the plate at 0.1 mm with a saved resin.
    fn slice(&mut self) {
        let mut resin = Profile::new(Kind::Resin, "My grey");
        let layer_height = ParamName::new("layer_height").unwrap();
        resin.set(&layer_height, Value::mm(0.1)).unwrap();
        self.engine.library().save(resin).unwrap();
        let plate = Value::Ref(Some(self.first(PLATE)));
        let name = Value::Text("My grey".to_owned());
        self.run("plate.set_resin", &[("plate", plate), ("name", name)]);
        self.run("slice.run", &[]);
    }

    fn first(&self, kind: &str) -> ObjectId {
        let kind = KindId::parse(kind).unwrap();
        let document = self.engine.session().editor().document();
        document.objects_of_kind(&kind).next().unwrap().id()
    }

    /// Each problem with its sentence.
    fn problems(&self) -> Vec<(String, Problem)> {
        let registry = self.engine.session().registry();
        self.engine
            .problems()
            .into_iter()
            .map(|problem| (registry.text(&problem.text), problem))
            .collect()
    }

    /// Makes the call and pumps until it is answered.
    fn call(&mut self, function: &str, arguments: Json) -> ControlAnswer {
        let (sender, receiver) = mpsc::channel();
        let left = self.engine.answer(PendingCall {
            request: request_from_json(function, &arguments).unwrap(),
            on_reply: Box::new(move |reply| sender.send(reply).unwrap()),
        });
        assert!(left.is_none(), "{function} needs a window");
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            if let Ok(reply) = receiver.try_recv() {
                return reply.unwrap();
            }
            assert!(Instant::now() < deadline, "{function} was not answered");
            self.engine.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn an_open_model_offers_repair_and_the_offer_works() {
    let mut scene = Scene::new("open", "knob", |triangles| {
        triangles.pop();
    });
    let problems = scene.problems();
    let [(text, problem)] = &problems[..] else {
        panic!("{problems:?}");
    };
    assert_eq!(text, "knob is not closed: 3 open edges.");
    let [fix] = &problem.fixes[..] else {
        panic!("{problem:?}");
    };
    let FixAct::Run { command, params } = &fix.act else {
        panic!("{fix:?}");
    };

    scene.engine.run(command, params, None).unwrap();
    scene.settle();

    let problems = scene.problems();
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_model_wound_inwards_offers_repair_and_is_sliced_after_it() {
    let mut scene = Scene::new("inwards", "cup", |triangles| {
        for triangle in triangles {
            triangle.swap(1, 2);
        }
    });
    let problems = scene.problems();
    let [(text, problem)] = &problems[..] else {
        panic!("{problems:?}");
    };
    assert_eq!(text, "cup has a surface that faces the wrong way.");
    let [fix] = &problem.fixes[..] else {
        panic!("{problem:?}");
    };
    let FixAct::Run { command, params } = &fix.act else {
        panic!("{fix:?}");
    };

    scene.engine.run(command, params, None).unwrap();
    scene.settle();

    let problems = scene.problems();
    assert!(problems.is_empty(), "{problems:?}");
    scene.slice();
    let slice = scene.call("read_slice", json!({})).to_json();
    assert!(
        slice["numbers"]["resin_ml"].as_f64().unwrap() > 0.9,
        "{slice}"
    );
}

#[test]
fn a_model_over_the_edge_says_side_and_distance() {
    let mut scene = Scene::new("over", "lid", |_| {});
    let model = scene.first(MODEL);
    let plate = scene.first(PLATE);
    let document = scene.engine.session().editor().document();
    let width = MachineValues::of(&plate::machine(document, plate).unwrap())
        .size_mm
        .x;
    let by = width + 1.0 - scene.engine.world_box(model).unwrap().max.x;

    scene.run(
        "object.move",
        &[
            ("objects", Value::RefList(vec![model])),
            ("by", Value::Point3(DVec3::X * by)),
        ],
    );

    let problems = scene.problems();
    let [(text, problem)] = &problems[..] else {
        panic!("{problems:?}");
    };
    assert_eq!(text, "lid sticks out 1.0 mm on the right.");
    let commands: Vec<String> = problem
        .fixes
        .iter()
        .filter_map(|fix| match &fix.act {
            FixAct::Run { command, .. } => Some(command.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(commands, ["object.move_in", "plate.arrange"], "{problem:?}");
}

#[test]
fn profiles_slice_and_layer_are_read_over_control() {
    let mut scene = Scene::new("control", "tile", |_| {});
    scene.slice();
    let waited = scene.call("wait", json!({ "until": "steps_ready" }));
    assert_eq!(waited, ControlAnswer::Waited { reached: true });

    let profiles = scene.call("read_profiles", json!({})).to_json();
    assert_eq!(profiles["resins"][0]["name"], "My grey");
    assert_eq!(profiles["machines"][0]["vulcan"], "machine");

    let slice = scene.call("read_slice", json!({})).to_json();
    assert_eq!(slice["state"], "ready", "{slice}");
    assert_eq!(slice["layers"], 100);
    assert!(slice["numbers"]["resin_ml"].as_f64().unwrap() > 0.9);

    let layer = json!({ "layer": 50, "longest_side": 256 });
    let ControlAnswer::Picture(picture) = scene.call("read_layer", layer) else {
        panic!("no picture");
    };
    assert_eq!(picture.width, 256);
    assert!(picture.png.starts_with(b"\x89PNG"));
}

#[test]
fn a_wall_and_a_distance_are_measured_over_control() {
    let mut scene = Scene::new("measure", "tile", |_| {});
    scene.slice();
    let model = scene.first(MODEL);
    let middle = scene.engine.world_box(model).unwrap().centre();
    let from = [middle.x, middle.y];
    let to = [middle.x + 3.0, middle.y + 4.0];
    let mut measure = |arguments| scene.call("measure_layer", arguments).to_json();

    // The box is 10 mm across, to within a pixel of the screen.
    let wall = measure(json!({ "layer": 50, "from": from }));
    assert!(
        (wall["wall_mm"].as_f64().unwrap() - 10.0).abs() < 0.05,
        "{wall}"
    );
    let distance = measure(json!({ "layer": 50, "from": from, "to": to }));
    let length = distance["distance_mm"].as_f64().unwrap();
    assert!((length - 5.0).abs() < 1e-9, "{distance}");
    let beside = measure(json!({ "layer": 50, "from": [1.0, 1.0] }));
    assert_eq!(beside, json!({ "wall_mm": null }));
}

/// Draws every picture of a print file in one grey.
struct Grey;

impl PlatePictures for Grey {
    fn draw(
        &self,
        _: &[(Arc<Mesh>, DAffine3, [f32; 3])],
        _: DVec3,
        [width, height]: [u32; 2],
    ) -> Option<Vec<u8>> {
        Some(vec![128; (width * height * 4) as usize])
    }
}

#[test]
fn the_pictures_of_a_slice_are_read_over_control() {
    let mut scene = Scene::drawn("pictures", "tile", |_| {}, Some(Arc::new(Grey)));
    scene.slice();
    let sizes = scene.call("read_slice", json!({})).to_json()["pictures"].clone();

    for (picture, size) in sizes.as_array().unwrap().iter().enumerate() {
        let arguments = json!({ "picture": picture });
        let ControlAnswer::Picture(held) = scene.call("read_print_picture", arguments) else {
            panic!("no picture");
        };
        assert_eq!(json!([held.width, held.height]), *size);
        assert!(held.png.starts_with(b"\x89PNG"));
    }
    assert!(!sizes.as_array().unwrap().is_empty(), "{sizes}");
    let ControlAnswer::Picture(all) = scene.call("read_all_layers", json!({})) else {
        panic!("no picture of all layers");
    };
    assert!(all.width > 0 && all.height > 0);
    assert!(all.png.starts_with(b"\x89PNG"));
}

/// The problems left after the button of a failed Repair step has been pressed, for a box of which
/// only the first `triangles` triangles are there.
fn rebuilt(test: &str, triangles: usize) -> Vec<String> {
    let mut scene = Scene::new(test, "knob", |all| all.truncate(triangles));
    let model = Value::Ref(Some(scene.first(MODEL)));
    let kind = Value::Text("step.repair".to_owned());
    scene.run("step.add", &[("model", model), ("kind", kind)]);
    let problems = scene.problems();
    let [(text, problem)] = &problems[..] else {
        panic!("{problems:?}");
    };
    assert!(text.ends_with("so nothing changed. Try Rebuild."), "{text}");
    let Some(FixAct::Run { command, params }) = problem.fixes.last().map(|fix| &fix.act) else {
        panic!("{problem:?}");
    };

    scene.engine.run(command, params, None).unwrap();
    scene.settle();

    scene.problems().into_iter().map(|(text, _)| text).collect()
}

#[test]
fn rebuild_closes_the_model_or_says_why_not() {
    let closed = rebuilt("rebuild-one", 1);
    assert!(
        !closed.iter().any(|text| text.contains("close")),
        "{closed:?}"
    );
    let flat = rebuilt("rebuild-flat", 2);
    assert_eq!(
        flat,
        ["This model encloses no space, so it cannot be drawn anew."]
    );
}

#[test]
fn a_stroke_partly_cut_away_says_so_and_confirm_keeps_what_is_left() {
    let mut scene = Scene::new("partly", "knob", |_| {});
    let model = scene.first(MODEL);
    let spot = |x: f64| Value::Spot {
        at: DVec3::new(x, 5.0, 10.0),
        facing: DVec3::Z,
        origin: 0,
    };
    let spots = Value::List(vec![spot(2.0), spot(5.0), spot(8.0)]);
    let on = ("model", Value::Ref(Some(model)));
    scene.run("shape.paint", &[on.clone(), ("spots", spots)]);
    // A cut before the paint takes away the half beyond x = 5.
    let import = scene::steps_of(scene.engine.session().editor().document(), model)[0];
    let kind = Value::Text("step.cut".to_owned());
    let after = Value::Ref(Some(import));
    scene.run("step.add", &[on, ("kind", kind), ("after", after)]);
    let cut = scene::steps_of(scene.engine.session().editor().document(), model)[1];
    for (setting, value) in [
        ("at", Value::Point3(DVec3::X * 5.0)),
        ("normal", Value::Point3(DVec3::X)),
        ("keep", Value::Choice("other".to_owned())),
    ] {
        let step = ("step", Value::Ref(Some(cut)));
        let name = ("name", Value::Text(setting.to_owned()));
        scene.run("step.set", &[step, name, ("value", value)]);
    }

    let problems = scene.problems();
    let [(text, problem)] = &problems[..] else {
        panic!("{problems:?}");
    };
    assert_eq!(text, "Part of stroke 1 is gone.");
    let [confirm, remove] = &problem.fixes[..] else {
        panic!("{problem:?}");
    };
    let FixAct::Run { command, params } = &remove.act else {
        panic!("{remove:?}");
    };
    assert_eq!(command.to_string(), "step.remove_item");
    assert!(!params.is_empty());
    let FixAct::Run { command, params } = &confirm.act else {
        panic!("{confirm:?}");
    };

    scene.engine.run(command, params, None).unwrap();
    scene.settle();

    let problems = scene.problems();
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn plugs_of_holes_switched_off_are_empty_and_the_plate_is_still_sliced() {
    let mut scene = Scene::new("no-plugs", "block", |_| {});
    let model = Value::Ref(Some(scene.first(MODEL)));
    let hollow = Value::Text(scene::HOLLOW.to_owned());
    scene.run("step.add", &[("model", model.clone()), ("kind", hollow)]);
    let spot = Value::Spot {
        at: DVec3::new(5.0, 5.0, 10.0),
        facing: DVec3::Z,
        origin: 2,
    };
    let plug = ("plug", Value::Bool(true));
    scene.run("shape.add_hole", &[("model", model), ("spot", spot), plug]);
    let document = scene.engine.session().editor().document();
    let step = document
        .objects()
        .find(|object| object.kind().to_string() == scene::HOLES)
        .map(vulcan_graph::Object::id)
        .expect("the hole has its step");
    let off = ("on", Value::Bool(false));
    scene.run("step.set_on", &[("step", Value::Ref(Some(step))), off]);

    let said: Vec<String> = scene.problems().into_iter().map(|(text, _)| text).collect();
    assert!(said.iter().all(|text| !text.contains("plugs")), "{said:?}");
    scene.slice();
    let plate = scene.first(PLATE);
    assert_eq!(scene.engine.slice(plate).state, SliceState::Ready);
}
