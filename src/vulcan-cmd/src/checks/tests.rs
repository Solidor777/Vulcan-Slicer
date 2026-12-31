// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the live checks of supported models.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::step::StepType;
use vulcan_graph::{Item, KindId, ObjectId, ParamValues, Value, built_in_name as name};
use vulcan_io::write_stl;
use vulcan_ops::supports::SupportsStep;
use vulcan_task::PoolConfig;

use super::*;
use crate::engine::{Engine, EngineConfig, Ran};
use crate::fixtures::{cmd, pick_printer};
use crate::issues::tests::save_resin;
use crate::issues::{Issue, IssueKind, IssueList};
use crate::{CommandError, JobState};

/// A folder for one test, moved to the recycle bin at the end.
struct Folder(PathBuf);

/// An engine holding one model.
struct Supported {
    engine: Engine,
    model: ObjectId,
    step: ObjectId,
    /// Goes after the engine, which holds files in it.
    _folder: Folder,
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_io::recycle(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

/// Adds the box from `min` to `max` to `mesh`.
fn add_box(mesh: &mut Mesh, [x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3]) {
    let base = mesh.vertices.len() as u32;
    for z in [z0, z1] {
        mesh.vertices
            .extend([[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| Vec3::new(x, y, z)));
    }
    let faces = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    mesh.faces
        .extend(faces.map(|face| face.map(|corner| base + corner)));
}

impl Supported {
    /// A slab 2 mm thick with a block 5 mm wide 10 mm above it, in one mesh, with a Supports
    /// step that has no rules and lifts nothing.
    fn hanging_block(test: &str) -> Supported {
        pick_printer(&Supported::folder_of(test).join("data"));
        Supported::without_printer(test)
    }

    fn folder_of(test: &str) -> PathBuf {
        std::env::temp_dir().join(format!("vulcan-checks-{test}-{}", std::process::id()))
    }

    /// The same, in an engine in which no printer was ever picked.
    fn without_printer(test: &str) -> Supported {
        let folder = Supported::folder_of(test);
        fs::create_dir_all(&folder).unwrap();
        let folder = Folder(folder);
        let mut mesh = Mesh::default();
        add_box(&mut mesh, [0.0, 0.0, 0.0], [20.0, 20.0, 2.0]);
        add_box(&mut mesh, [7.5, 7.5, 12.0], [12.5, 12.5, 17.0]);
        let file = folder.0.join("hanging.stl");
        write_stl(&file, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
        let mut engine = Engine::new(EngineConfig {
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
        let paths = Value::List(vec![Value::Path(file)]);
        let settings = ParamValues::from([(name("paths"), paths)]);
        let Ran::Job(job) = engine.run(&cmd("file.import"), &settings, None).unwrap() else {
            panic!("the import is a job");
        };
        pump_until(&mut engine, |engine| {
            let mut jobs = engine.jobs().iter();
            !jobs.any(|info| info.id == job && info.state == JobState::Running)
        });
        let kind = KindId::parse(MODEL).unwrap();
        let document = engine.session().editor().document();
        let model = document.objects_of_kind(&kind).next().unwrap().id();
        let mut supported = Supported {
            engine,
            _folder: folder,
            model,
            step: model,
        };
        supported.run(
            "step.add",
            [
                ("model", Value::Ref(Some(model))),
                ("kind", Value::Text("step.supports".to_owned())),
            ],
        );
        let document = supported.engine.session().editor().document();
        supported.step = *scene::steps_of(document, model).last().unwrap();
        supported.set("lift", Value::mm(0.0));
        supported.set("rules", Value::Items(Vec::new()));
        supported
    }

    fn run<const N: usize>(&mut self, command: &str, settings: [(&str, Value); N]) {
        let settings = settings.map(|(setting, value)| (name(setting), value));
        self.engine
            .run(&cmd(command), &ParamValues::from(settings), None)
            .unwrap();
    }

    fn set(&mut self, setting: &str, value: Value) {
        self.run(
            "step.set",
            [
                ("step", Value::Ref(Some(self.step))),
                ("name", Value::Text(setting.to_owned())),
                ("value", value),
            ],
        );
    }

    /// The islands of the model once it is checked as it is.
    fn checked(&mut self) -> Vec<Issue> {
        pump_until(&mut self.engine, |engine| {
            issues(engine).state == CheckState::Ready
        });
        islands(&self.engine)
    }
}

/// The issues of the plate.
fn issues(engine: &Engine) -> Arc<IssueList> {
    let kind = KindId::parse(scene::PLATE).unwrap();
    let document = engine.session().editor().document();
    let plate = document.objects_of_kind(&kind).next().unwrap().id();
    engine.issues(plate)
}

fn islands(engine: &Engine) -> Vec<Issue> {
    let mut found = issues(engine).issues.clone();
    found.retain(|issue| issue.kind == IssueKind::Island);
    found
}

fn pump_until(engine: &mut Engine, done: impl Fn(&Engine) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(100);
    loop {
        engine.pump();
        if done(engine) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the wait did not end {:?}",
            issues(engine)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A new item of the list `setting` of the Supports step.
fn item(setting: &str, kind: &str) -> Item {
    let params = &SupportsStep.schema().params;
    let def = params
        .defs()
        .iter()
        .find(|def| def.name.as_str() == setting)
        .unwrap();
    def.ty
        .new_item(&name(kind), &ParamValues::new(), &[])
        .unwrap()
}

#[test]
fn a_hanging_block_is_listed_and_a_support_takes_it_off() {
    let mut supported = Supported::hanging_block("hanging");
    let found = supported.checked();
    let [island] = &found[..] else {
        panic!("one island, not {found:?}");
    };
    // The block starts 12 mm up, and layers are 0.05 mm.
    assert_eq!(island.layer, Some(240));
    let on_plate = supported.engine.world_box(supported.model).unwrap();
    let in_model = island.at - on_plate.min;
    assert!((7.5..12.5).contains(&in_model.x), "{in_model}");
    assert!((7.5..12.5).contains(&in_model.y), "{in_model}");
    assert!((12.0..12.05).contains(&in_model.z), "{in_model}");

    let mut medium = item("types", "type");
    medium
        .values
        .insert(name("name"), Value::Text("Medium".to_owned()));
    supported.set("types", Value::Items(vec![medium]));
    supported.set("rules", Value::Items(vec![item("rules", "islands")]));
    assert_eq!(supported.checked(), []);
}

#[test]
fn a_linked_copy_turned_over_is_checked_as_it_stands() {
    save_resin(&Supported::folder_of("turned-copy").join("data"));
    let mut supported = Supported::hanging_block("turned-copy");
    // Without supports the layer height is the resin's.
    let kind = KindId::parse(scene::PLATE).unwrap();
    let document = supported.engine.session().editor().document();
    let plate = document.objects_of_kind(&kind).next().unwrap().id();
    let resin = Value::Text("Grey".to_owned());
    supported.run(
        "plate.set_resin",
        [("plate", Value::Ref(Some(plate))), ("name", resin)],
    );
    supported.run("step.remove", [("step", Value::Ref(Some(supported.step)))]);
    let model = supported.model;
    supported.run("object.copy", [("objects", Value::RefList(vec![model]))]);
    let document = supported.engine.session().editor().document();
    let kind = KindId::parse(MODEL).unwrap();
    let ids = document.objects_of_kind(&kind).map(|object| object.id());
    let copy = ids.filter(|&other| other != model).last().unwrap();
    let own = vulcan_graph::copies::own_place(document, copy).unwrap();
    let over = DVec3::new(std::f64::consts::PI, 0.0, 0.0);
    supported.run(
        "step.set",
        [
            ("step", Value::Ref(Some(own))),
            ("name", Value::Text("turn".to_owned())),
            ("value", Value::Rotation(over)),
        ],
    );

    // Turned over, the slab hangs 10 mm above the block, 15 mm up.
    let mut found: Vec<_> = supported
        .checked()
        .iter()
        .map(|island| (island.model, island.layer))
        .collect();
    found.sort();
    assert_eq!(found, [(Some(model), Some(240)), (Some(copy), Some(300))]);
}

#[test]
fn a_move_on_the_plate_checks_nothing_again() {
    let mut supported = Supported::hanging_block("move");
    let before = supported.checked();
    let model = supported.model;
    let found = Arc::clone(&supported.engine.checks.models[&model].found);
    let by = DVec3::new(10.0, 0.0, 0.0);
    supported.run(
        "object.move",
        [
            ("objects", Value::RefList(vec![model])),
            ("by", Value::Point3(by)),
        ],
    );
    assert_eq!(issues(&supported.engine).state, CheckState::Ready);
    assert!(Arc::ptr_eq(
        &found,
        &supported.engine.checks.models[&model].found
    ));
    let after = islands(&supported.engine);
    assert!(after[0].at.distance(before[0].at + by) < 1e-9);
}

#[test]
fn a_check_that_fails_is_not_shown_as_done() {
    let mut supported = Supported::hanging_block("failed");
    supported.checked();
    let model = supported.model;
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    supported.engine.checks.running = Some(Running {
        model,
        made_from: supported.engine.checks.models[&model].wanted.unwrap(),
        task: pool.submit(Queue::Background, "test", |_| None),
    });
    pump_until(&mut supported.engine, |engine| {
        issues(engine).state == CheckState::Failed
    });
    let told = supported.engine.problems().iter().any(|problem| {
        problem.model == Some(model) && problem.text.key().to_string() == "problem.unchecked"
    });
    assert!(told);
}

#[test]
fn a_failed_check_leaves_no_old_islands() {
    let mut supported = Supported::hanging_block("old-islands");
    assert_eq!(supported.checked().len(), 1);
    let model = supported.model;
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    supported.engine.checks.running = Some(Running {
        model,
        made_from: supported.engine.checks.models[&model].wanted.unwrap(),
        task: pool.submit(Queue::Background, "test", |_| None),
    });
    pump_until(&mut supported.engine, |engine| {
        issues(engine).state == CheckState::Failed
    });
    assert_eq!(islands(&supported.engine), []);
}

#[test]
fn without_a_printer_the_checks_ask_for_one_and_run_once_it_is_chosen() {
    let mut supported = Supported::without_printer("no-printer");
    assert_eq!(issues(&supported.engine).state, CheckState::NoPrinter);
    let next = cmd("issue.next");
    let settings = ParamValues::new();
    let Err(CommandError::Failed(why)) = supported.engine.run(&next, &settings, None) else {
        panic!("the next issue was not refused");
    };
    let said = supported.engine.session().registry().text(&why);
    assert_eq!(said, "Choose a printer first.");

    let kind = KindId::parse(scene::PLATE).unwrap();
    let document = supported.engine.session().editor().document();
    let plate = document.objects_of_kind(&kind).next().unwrap().id();
    let printer = Value::Text("Elegoo Saturn".to_owned());
    supported.run(
        "plate.set_machine",
        [("plate", Value::Ref(Some(plate))), ("name", printer)],
    );

    assert_eq!(supported.checked().len(), 1);
}

#[test]
fn a_tip_thinner_than_the_printer_makes_is_named_once_it_stands() {
    let mut supported = Supported::hanging_block("thin-tip");
    // A pixel of the Saturn is 0.05 mm.
    let kind = KindId::parse(scene::PLATE).unwrap();
    let document = supported.engine.session().editor().document();
    let plate = document.objects_of_kind(&kind).next().unwrap().id();
    let printer = Value::Text("Elegoo Saturn".to_owned());
    supported.run(
        "plate.set_machine",
        [("plate", Value::Ref(Some(plate))), ("name", printer)],
    );
    let mut thin = item("types", "type");
    thin.values
        .insert(name("name"), Value::Text("Medium".to_owned()));
    thin.values.insert(name("tip"), Value::mm(0.05));
    supported.set("types", Value::Items(vec![thin]));
    let told = |engine: &Engine| {
        let problems = engine.problems().into_iter();
        problems
            .filter(|problem| problem.text.key().to_string() == "problem.thin_tip")
            .map(|problem| engine.session().registry().text(&problem.text))
            .collect::<Vec<_>>()
    };
    supported.checked();
    assert_eq!(told(&supported.engine), [""; 0]);

    supported.set("rules", Value::Items(vec![item("rules", "islands")]));
    supported.checked();

    assert_eq!(
        told(&supported.engine),
        ["Support type Medium: the smallest tip that prints here is 0.08 mm."]
    );
}
