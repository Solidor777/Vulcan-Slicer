// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the ghost of a support.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use serde_json::{Map, Value as Json};
use vulcan_graph::KindId;
use vulcan_graph::project::value_to_json;
use vulcan_graph::scene::{self, MODEL};
use vulcan_io::write_stl;
use vulcan_task::PoolConfig;

use super::*;
use crate::JobState;
use crate::engine::EngineConfig;
use crate::fixtures::cmd;

/// An engine holding a 10 mm cube. Its folder is moved to the recycle bin at the end.
pub(in crate::supports) struct Cube {
    folder: PathBuf,
    pub(in crate::supports) engine: Engine,
    pub(in crate::supports) model: ObjectId,
}

impl Cube {
    pub(in crate::supports) fn new(test: &str) -> Cube {
        let id = format!("vulcan-ghost-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("cube.stl");
        let corners = (0..8u32)
            .map(|i| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) * 10.0)
            .collect();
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
        let mesh = Mesh::new(corners, faces);
        write_stl(&path, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
        let engine = Engine::new(EngineConfig {
            data: folder.join("data"),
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
        let mut cube = Cube {
            folder,
            model: ObjectId::from_raw(1).unwrap(),
            engine,
        };
        let paths = Value::List(vec![Value::Path(path)]);
        cube.run("file.import", &[("paths", paths)]);
        let kind = KindId::parse(MODEL).unwrap();
        let document = cube.engine.session().editor().document();
        cube.model = document.objects_of_kind(&kind).next().unwrap().id();
        cube
    }

    /// Runs a command and pumps until its job and all steps have ended.
    pub(in crate::supports) fn run(&mut self, command: &str, settings: &[(&str, Value)]) {
        let settings: ParamValues = settings
            .iter()
            .map(|(id, value)| (name(id), value.clone()))
            .collect();
        self.engine.run(&cmd(command), &settings, None).unwrap();
        self.pump_until(|engine| {
            let mut jobs = engine.jobs().iter();
            !jobs.any(|job| job.state == JobState::Running) && engine.evaluator().is_settled()
        });
    }

    pub(in crate::supports) fn pump_until(&mut self, done: impl Fn(&Engine) -> bool) {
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

    /// Adds a step of `kind` to the model and gives its id.
    pub(in crate::supports) fn add_step(&mut self, kind: &str) -> ObjectId {
        let model = Value::Ref(Some(self.model));
        let asked = Value::Text(kind.to_owned());
        self.run("step.add", &[("model", model), ("kind", asked)]);
        let document = self.engine.session().editor().document();
        // A new step goes before the model's own Place.
        scene::steps_of(document, self.model)
            .into_iter()
            .rfind(|&step| document.object(step).unwrap().kind().to_string() == kind)
            .unwrap()
    }

    /// Adds an item of `kind` with `values` to the list `setting` of `step`.
    pub(in crate::supports) fn add_item(
        &mut self,
        step: ObjectId,
        setting: &str,
        kind: &str,
        values: &ParamValues,
    ) {
        let values: Map<String, Json> = values
            .iter()
            .map(|(setting, value)| (setting.to_string(), value_to_json(value)))
            .collect();
        self.run(
            "step.add_item",
            &[
                ("step", Value::Ref(Some(step))),
                ("setting", Value::Text(setting.to_owned())),
                ("kind", Value::Text(kind.to_owned())),
                ("values", Value::Text(Json::Object(values).to_string())),
            ],
        );
    }

    /// A Supports step with no rules, and an Edit supports step with the built-in type Medium.
    pub(in crate::supports) fn support_steps(&mut self) -> (ObjectId, ObjectId) {
        let supports = self.add_step("step.supports");
        let none = Value::Items(Vec::new());
        self.run(
            "step.set",
            &[
                ("step", Value::Ref(Some(supports))),
                ("name", Value::Text("rules".to_owned())),
                ("value", none),
            ],
        );
        let edits = self.add_step("step.edit_supports");
        let mut medium = lock(&self.engine.library)
            .get(Kind::SupportType, "Medium")
            .unwrap()
            .values
            .clone();
        medium.insert(name("name"), Value::Text("Medium".to_owned()));
        self.add_item(edits, "types", "type", &medium);
        (supports, edits)
    }

    /// The point `x`, `y` of the way across the box round the model, on the plate.
    pub(in crate::supports) fn under(&self, x: f64, y: f64) -> DVec3 {
        let around = self.engine.world_box(self.model).unwrap();
        let size = around.size();
        DVec3::new(around.min.x + x * size.x, around.min.y + y * size.y, 0.0)
    }

    /// The corners of each face of the supports of the model, on the plate.
    fn support_faces(&self) -> Vec<[DVec3; 3]> {
        let bodies = self.engine.evaluator().bodies(self.model, None).unwrap();
        let support = bodies
            .bodies
            .iter()
            .find(|body| body.role == BodyRole::Support)
            .unwrap();
        faces(&support.mesh, &support.placement)
    }

    /// The ghost of a new support under the point `x`, `y` of the model.
    fn ghost_under(&mut self, x: f64, y: f64) -> Arc<Ghost> {
        let ask = GhostAsk::Add {
            from: self.under(x, y) - DVec3::Z * 10.0,
            direction: DVec3::Z,
            type_name: "Medium".to_owned(),
            shape: Shape::Tree,
            lean: 45.0_f64.to_radians(),
        };
        self.engine.ask_ghost(self.model, Some(ask.clone()));
        self.pump_until(|engine| engine.ghost().is_some_and(|ghost| ghost.ask == ask));
        self.engine.ghost().unwrap()
    }

    /// Closes the engine, which waits for what it still writes, and recycles the folder.
    pub(in crate::supports) fn close(self) {
        self.engine.close().unwrap();
        // The workers finish their queued work after the engine is gone, so a file may still be open.
        if let Err(error) = vulcan_io::recycle(&self.folder) {
            eprintln!("{} stays: {error}", self.folder.display());
        }
    }
}

fn faces(mesh: &Mesh, placement: &DAffine3) -> Vec<[DVec3; 3]> {
    (0..mesh.faces.len())
        .map(|face| {
            mesh.corners(face)
                .map(|corner| placement.transform_point3(corner.as_dvec3()))
        })
        .collect()
}

/// Whether `made` has each face of `ghost`, corner by corner within 0.01 mm.
fn has(made: &[[DVec3; 3]], ghost: &[[DVec3; 3]]) -> bool {
    ghost.iter().all(|face| {
        made.iter()
            .any(|other| face.iter().zip(other).all(|(a, b)| a.distance(*b) < 0.01))
    })
}

#[test]
fn a_ghost_shows_what_the_command_then_makes() {
    let mut cube = Cube::new("shows");
    let ghost_faces = |ghost: &Ghost| {
        let (mesh, placement) = ghost.made.clone().unwrap();
        faces(&mesh, &placement)
    };
    // The model has no supports yet.
    let first = cube.ghost_under(0.3, 0.3);
    let (supports, edits) = cube.support_steps();
    // A ghost has no raft under it, and a raft changes what a tree stands on.
    cube.run(
        "step.set",
        &[
            ("step", Value::Ref(Some(supports))),
            ("name", Value::Text("raft".to_owned())),
            ("value", Value::Choice("none".to_owned())),
        ],
    );
    cube.add_item(edits, "edits", "add", &first.edit.as_ref().unwrap().values);
    let (ghost, made) = (ghost_faces(&first), cube.support_faces());
    assert_eq!(made.len(), ghost.len());
    assert!(has(&made, &ghost));

    let second = cube.ghost_under(0.7, 0.7);
    cube.add_item(edits, "edits", "add", &second.edit.as_ref().unwrap().values);
    let (ghost, all) = (ghost_faces(&second), cube.support_faces());
    assert_eq!(all.len(), made.len() + ghost.len());
    assert!(has(&all, &ghost));
    cube.close();
}
