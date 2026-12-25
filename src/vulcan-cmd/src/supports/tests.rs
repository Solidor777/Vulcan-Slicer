// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::scene::EDIT_SUPPORTS;
use vulcan_graph::scene::{self, MODEL, SUPPORTS};
use vulcan_graph::{BodyRole, Item, KindId, ObjectId, ParamValues, Value, built_in_name as name};
use vulcan_io::write_stl;
use vulcan_profile::Kind;
use vulcan_support::SupportSet;
use vulcan_task::PoolConfig;

use crate::JobState;
use crate::engine::{Engine, EngineConfig};
use crate::fixtures::cmd;
use crate::profiles::{SharedLibrary, lock};

/// An engine that holds a 10 mm cube, and the library its support commands use.
/// Its folder is moved to the recycle bin at the end.
struct Bench {
    folder: PathBuf,
    library: SharedLibrary,
    engine: Engine,
}

impl Bench {
    fn new(test: &str) -> Bench {
        let cube = [(Vec3::ZERO, Vec3::splat(10.0))];
        Bench::holding(test, &cube)
    }

    /// An engine that holds one model of boxes, each from its lowest to its highest corner.
    fn holding(test: &str, boxes: &[(Vec3, Vec3)]) -> Bench {
        let id = format!("vulcan-supports-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(id);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("cube.stl");
        let corners = boxes
            .iter()
            .flat_map(|&(low, high)| {
                (0..8u32).map(move |i| {
                    let top = Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32);
                    low + (high - low) * top
                })
            })
            .collect();
        let sides = [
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
        let faces = (0..boxes.len() as u32)
            .flat_map(|at| sides.map(|side| side.map(|corner| at * 8 + corner)))
            .collect();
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
        let mut bench = Bench {
            folder,
            library: Arc::clone(&engine.library),
            engine,
        };
        bench.run(
            "file.import",
            &[("paths", Value::List(vec![Value::Path(path)]))],
        );
        bench
    }

    fn model(&self) -> ObjectId {
        let kind = KindId::parse(MODEL).unwrap();
        let document = self.engine.session().editor().document();
        document.objects_of_kind(&kind).next().unwrap().id()
    }

    /// Runs a command and pumps until its job and all steps have ended.
    fn run(&mut self, command: &str, settings: &[(&str, Value)]) {
        let settings: ParamValues = settings
            .iter()
            .map(|(id, value)| (name(id), value.clone()))
            .collect();
        self.engine.run(&cmd(command), &settings, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.engine.pump();
            let jobs = self.engine.jobs();
            let running = jobs.iter().any(|job| job.state == JobState::Running);
            if !running && self.engine.evaluator().is_settled() {
                return;
            }
            assert!(Instant::now() < deadline, "the work did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn transform(&mut self, command: &str, by: Value) {
        let objects = Value::RefList(vec![self.model()]);
        self.run(command, &[("objects", objects), ("by", by)]);
    }

    fn supports_step(&self) -> Option<ObjectId> {
        let document = self.engine.session().editor().document();
        scene::steps_of(document, self.model())
            .into_iter()
            .find(|&step| {
                let kind = document.object(step).unwrap().kind().name().to_string();
                kind == SUPPORTS
            })
    }

    /// The description the Supports step gave.
    fn description(&self) -> Arc<SupportSet> {
        let bodies = self.engine.evaluator().bodies(self.model(), None).unwrap();
        Arc::clone(&bodies.supports.as_ref().unwrap().set)
    }

    /// The height of the lowest point of the model's parts.
    fn lowest_mm(&self) -> f64 {
        let bodies = self.engine.evaluator().bodies(self.model(), None).unwrap();
        bodies
            .bodies
            .iter()
            .filter(|body| body.role == BodyRole::Part)
            .filter_map(|body| vulcan_geom::placed_bounds(&body.mesh, &body.placement))
            .map(|bounds| bounds.min.z)
            .fold(f64::MAX, f64::min)
    }

    /// The types the Supports step holds.
    fn types(&self) -> Vec<Item> {
        let document = self.engine.session().editor().document();
        let step = document.object(self.supports_step().unwrap()).unwrap();
        match step.value(&name("types")) {
            Some(Value::Items(types)) => types.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// Closes the engine, which waits for what it still writes, and recycles the folder.
    fn close(self) {
        self.engine.close().unwrap();
        // The workers finish their queued work after the engine is gone, so a file may still be open.
        if let Err(error) = vulcan_io::recycle(&self.folder) {
            eprintln!("{} stays: {error}", self.folder.display());
        }
    }
}

#[test]
fn adding_supports_raises_the_model_and_one_undo_takes_it_back() {
    let mut bench = Bench::new("add");
    let models = Value::RefList(vec![bench.model()]);

    bench.run("support.add", &[("models", models)]);

    assert!(
        (bench.lowest_mm() - 5.0).abs() < 1e-4,
        "{}",
        bench.lowest_mm()
    );
    assert!(!bench.description().tips.is_empty());

    bench.run("edit.undo", &[]);

    assert!(bench.lowest_mm().abs() < 1e-4, "{}", bench.lowest_mm());
    assert_eq!(bench.supports_step(), None);
    bench.close();
}

#[test]
fn moving_and_turning_on_the_plate_runs_no_step() {
    let mut bench = Bench::new("move");
    let models = Value::RefList(vec![bench.model()]);
    bench.run("support.add", &[("models", models)]);
    let before = bench.description();

    bench.transform("object.move", Value::Point3(DVec3::new(20.0, 10.0, 0.0)));
    bench.transform("object.turn", Value::Rotation(DVec3::new(0.0, 0.0, 0.7)));

    assert!(Arc::ptr_eq(&before, &bench.description()));

    bench.transform("object.turn", Value::Rotation(DVec3::new(0.1, 0.0, 0.0)));

    assert!(!Arc::ptr_eq(&before, &bench.description()));
    bench.close();
}

#[test]
fn a_changed_profile_leaves_the_project_alone() {
    let mut bench = Bench::new("profile");
    let models = Value::RefList(vec![bench.model()]);
    bench.run("support.add", &[("models", models)]);
    let step = ("step", Value::Ref(bench.supports_step()));
    let text = |text: &str| Value::Text(text.to_owned());
    let save = [
        step.clone(),
        ("type", text("Medium")),
        ("name", text("Mine")),
    ];
    bench.run("support.save_type", &save);
    let using = [step, ("item", Value::Int(1)), ("name", text("Mine"))];
    bench.run("support.use_type", &using);
    let held = bench.types();

    let mut changed = lock(&bench.library)
        .get(Kind::SupportType, "Mine")
        .unwrap()
        .clone();
    changed.set(&name("tip"), Value::mm(0.9)).unwrap();
    lock(&bench.library).save(changed).unwrap();
    bench.run("support.use_type", &using);

    assert_eq!(bench.types(), held);
    bench.close();
}

/// A spot on a face that looks down.
fn under(x: f64, y: f64, z: f64) -> Value {
    Value::Spot {
        at: DVec3::new(x, y, z),
        facing: -DVec3::Z,
    }
}

#[test]
fn the_first_edit_makes_the_step_and_one_undo_takes_it_back() {
    let mut bench = Bench::new("first-edit");
    let steps = |bench: &Bench| {
        let document = bench.engine.session().editor().document();
        scene::steps_of(document, bench.model())
            .into_iter()
            .map(|step| document.object(step).unwrap().kind().to_string())
            .collect::<Vec<_>>()
    };
    let before = steps(&bench);
    assert!(!before.iter().any(|kind| kind.starts_with("step.supports")));
    bench.run("support.place", &[("spot", under(5.0, 5.0, 0.0))]);
    let after = steps(&bench);
    // The new steps stand before an own Place that is split off the one the model had.
    let mut held = before.clone();
    held.extend([SUPPORTS, EDIT_SUPPORTS, "step.place"].map(str::to_owned));
    assert_eq!(after, held);
    assert_eq!(bench.description().tips.len(), 1);
    bench.run("edit.undo", &[]);
    assert_eq!(steps(&bench), before);
    bench.close();
}

#[test]
fn mirroring_puts_supports_on_the_other_side() {
    // A table top of 30 x 20 mm on a leg in its middle.
    let table = [
        (Vec3::new(-15.0, -10.0, 20.0), Vec3::new(15.0, 10.0, 22.0)),
        (Vec3::new(-2.0, -2.0, 0.0), Vec3::new(2.0, 2.0, 20.0)),
    ];
    let mut bench = Bench::holding("mirror", &table);
    let placed = [(-9.0, "Heavy"), (-13.0, "Light")];
    for (x, size) in placed {
        let size = Value::Text(size.to_owned());
        let at = under(x, 0.0, 20.0);
        bench.run("support.place", &[("spot", at), ("type", size)]);
    }
    // The light support stands on the heavy one, whose foot therefore stays.
    let to = Value::Point3(DVec3::new(-9.0, 6.0, 0.0));
    let at = under(-9.0, 0.0, 20.0);
    bench.run("support.move_foot", &[("spot", at), ("to", to)]);
    let why = bench.engine.jobs().iter().find_map(|job| match &job.state {
        JobState::Failed(why) => Some(why.clone()),
        _ => None,
    });
    let registry = bench.engine.session().registry();
    assert_eq!(
        why.map(|why| registry.text(&why)).as_deref(),
        Some("Another support stands on this one.")
    );

    let spots = placed.map(|(x, _)| under(x, 0.0, 20.0)).to_vec();
    bench.run("support.mirror", &[("spots", Value::List(spots))]);
    let set = bench.description();
    assert_eq!(set.tips.len(), 4, "{:?}", set.tips);
    for tip in &set.tips[..2] {
        let other = tip.spot.at * DVec3::new(-1.0, 1.0, 1.0);
        let twin = set.tips[2..]
            .iter()
            .any(|twin| twin.spot.at.distance(other) <= 0.05);
        assert!(twin, "no support at {other}: {:?}", set.tips);
    }
    bench.close();
}
