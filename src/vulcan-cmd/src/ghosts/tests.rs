// SPDX-License-Identifier: AGPL-3.0-only
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::{KindId, ObjectId, Value, built_in_name as name};
use vulcan_io::write_stl;
use vulcan_task::PoolConfig;

use super::*;
use crate::JobState;
use crate::engine::EngineConfig;
use crate::fixtures::cmd;

/// A folder of one test, recycled when the test ends.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_io::recycle(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

/// An engine with one imported model for each box. The fields drop in this order, so the engine
/// has let go of the folder when it is recycled.
pub(crate) struct Scene {
    pub(crate) engine: Engine,
    /// The models, in the order of their boxes.
    pub(crate) models: Vec<ObjectId>,
    _folder: Folder,
}

/// A box of `size` millimetres with a corner at the origin.
fn block(size: Vec3) -> Mesh {
    let corners = (0..8)
        .map(|at: u32| Vec3::new((at & 1) as f32, (at >> 1 & 1) as f32, (at >> 2) as f32) * size)
        .collect();
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let faces = sides
        .into_iter()
        .flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]])
        .collect();
    Mesh::new(corners, faces)
}

pub(crate) fn link(model: ObjectId) -> Value {
    Value::Ref(Some(model))
}

/// The place `at` of an imported surface that faces `facing`, as a setting.
pub(crate) fn spot(at: DVec3, facing: DVec3) -> Value {
    Value::Spot {
        at,
        facing,
        origin: 0,
    }
}

impl Scene {
    pub(crate) fn new(test: &str, sizes: &[Vec3]) -> Scene {
        let folder = format!("vulcan-ghosts-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = Folder(folder);
        let engine = Engine::new(EngineConfig {
            data: folder.0.join("data"),
            pool: PoolConfig {
                workers: 2,
                screen_workers: 0,
            },
            memory_limit_bytes: None,
            mods: Vec::new(),
            steps: Vec::new(),
            pictures: None,
        })
        .unwrap();
        let mut scene = Scene {
            engine,
            models: Vec::new(),
            _folder: folder,
        };
        for (index, &size) in sizes.iter().enumerate() {
            let path = scene._folder.0.join(format!("box{index}.stl"));
            let parts = [(block(size).into(), DAffine3::IDENTITY)];
            write_stl(&path, &parts, &mut |_| true).unwrap();
            let paths = Value::List(vec![Value::Path(path)]);
            scene.run("file.import", &[("paths", paths)]);
            let made = scene
                .all()
                .into_iter()
                .find(|model| !scene.models.contains(model));
            scene.models.push(made.unwrap());
        }
        scene
    }

    /// Runs a command and pumps until its job and all other work have ended.
    pub(crate) fn run(&mut self, command: &str, settings: &[(&str, Value)]) {
        let settings = settings
            .iter()
            .map(|(id, value)| (name(id), value.clone()))
            .collect();
        self.engine.run(&cmd(command), &settings, None).unwrap();
        self.settle();
    }

    pub(crate) fn settle(&mut self) {
        self.pump_until(|engine| {
            let mut jobs = engine.jobs().iter();
            !jobs.any(|job| job.state == JobState::Running) && engine.is_settled()
        });
    }

    pub(crate) fn pump_until(&mut self, done: impl Fn(&Engine) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.engine.pump();
            if done(&self.engine) {
                return;
            }
            assert!(Instant::now() < deadline, "the work did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn all(&self) -> Vec<ObjectId> {
        let kind = KindId::parse(MODEL).unwrap();
        let document = self.engine.session().editor().document();
        document
            .objects_of_kind(&kind)
            .map(|model| model.id())
            .collect()
    }

    /// The last step of `model` of the kind `kind`.
    pub(crate) fn step(&self, model: ObjectId, kind: &str) -> ObjectId {
        let document = self.engine.session().editor().document();
        scene::steps_of(document, model)
            .into_iter()
            .rfind(|&step| document.object(step).unwrap().kind().to_string() == kind)
            .unwrap()
    }
}

/// Whether `point` lies on a face of `mesh`, within 1 micrometre.
fn lies_on(mesh: &Mesh, point: DVec3) -> bool {
    (0..mesh.faces.len()).any(|face| {
        let [a, b, c] = mesh.corners(face).map(Vec3::as_dvec3);
        let normal = (b - a).cross(c - a).normalize_or_zero();
        let inside = [(a, b), (b, c), (c, a)].into_iter().all(|(from, to)| {
            let inwards = normal.cross(to - from).normalize_or_zero();
            inwards.dot(point - from) > -1e-3
        });
        inside && normal.dot(point - a).abs() < 1e-3
    })
}

fn ask(at: DVec3) -> HoleAsk {
    let spot = Spot {
        at,
        facing: DVec3::Z,
        origin: 0,
    };
    HoleAsk {
        spot,
        width_mm: 3.0,
        sides: None,
    }
}

/// A hollow box of 20 mm.
fn hollow(test: &str) -> (Scene, ObjectId) {
    let mut scene = Scene::new(test, &[Vec3::splat(20.0)]);
    let block = scene.models[0];
    let kind = Value::Text("step.hollow".to_owned());
    scene.run("step.add", &[("model", link(block)), ("kind", kind)]);
    (scene, block)
}

#[test]
fn the_ghost_is_the_hole_the_click_makes() {
    let (mut scene, block) = hollow("click");
    let at = DVec3::new(6.0, 6.0, 20.0);
    scene.engine.ask_hole(block, Some(ask(at)));
    scene.pump_until(|engine| engine.hole_ghost().is_some());
    let ghost = scene.engine.hole_ghost().unwrap();
    let drill = ghost.drill.clone().unwrap();

    scene.run(
        "shape.add_hole",
        &[("model", link(block)), ("spot", spot(at, DVec3::Z))],
    );

    let step = scene.step(block, "step.holes");
    let document = scene.engine.session().editor().document();
    let Some(&Value::Int(mark)) = document.object(step).unwrap().value(&name("mark")) else {
        panic!("the step has no mark");
    };
    let bodies = scene.engine.evaluator().bodies(block, Some(step)).unwrap();
    let part = &bodies.bodies[0];
    assert_eq!(ghost.to_plate, part.placement);
    let made: Vec<DVec3> = (0..part.mesh.faces.len())
        .filter(|&face| i64::from(part.mesh.origin(face)) == mark)
        .flat_map(|face| part.mesh.corners(face).map(Vec3::as_dvec3))
        .collect();
    assert!(!made.is_empty(), "no face was drilled");
    for &corner in &made {
        assert!(lies_on(&drill, corner), "{corner}");
    }
    // The mouth of the hole is as wide as that of the ghost.
    let across = made.iter().map(|corner| corner.x).fold(f64::MIN, f64::max);
    assert!((across - 7.5).abs() < 1e-3, "{across}");
}

#[test]
fn only_the_newest_ask_is_answered() {
    let (mut scene, block) = hollow("newest");
    let asks = [6.0, 10.0, 14.0].map(|x| ask(DVec3::new(x, 6.0, 20.0)));
    for one in &asks {
        scene.engine.ask_hole(block, Some(*one));
    }

    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        scene.engine.pump();
        if let Some(ghost) = scene.engine.hole_ghost() {
            assert_ne!(ghost.ask, asks[1], "an ask that had been replaced was run");
            if ghost.ask == asks[2] {
                return;
            }
        }
        assert!(Instant::now() < deadline, "the newest ask was not answered");
        std::thread::sleep(Duration::from_millis(5));
    }
}
