// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the list of issues.

use std::f64::consts::FRAC_PI_2;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use serde_json::{Value as Json, json};
use vulcan_geom::Mesh;
use vulcan_geom::view::Projection;
use vulcan_graph::scene::{self, MODEL, PLATE};
use vulcan_graph::{KindId, ParamName, ParamValues};
use vulcan_io::write_stl;
use vulcan_profile::{Kind, Library, Profile};
use vulcan_task::PoolConfig;

use super::*;
use crate::Problem;
use crate::control::PendingCall;
use crate::control::json::request_from_json;
use crate::engine::EngineConfig;
use crate::fixtures::{Folder, cmd, pick_printer};
use crate::{FixAct, JobState};

/// An engine whose plate has a printer and a resin of 0.05 mm layers, holding one model for each
/// mesh. The folder goes after the engine, which holds files in it.
struct Plate {
    engine: Engine,
    plate: ObjectId,
    models: Vec<ObjectId>,
    _folder: Folder,
}

impl Plate {
    /// Each model is the boxes of one list, each from its lowest corner to its highest.
    fn new(test: &str, models: &[&[[[f32; 3]; 2]]]) -> Plate {
        let mut made = Plate::without_resin(test, models);
        let plate = made.plate;
        made.run(
            "plate.set_resin",
            [
                ("plate", Value::Ref(Some(plate))),
                ("name", Value::Text("Grey".to_owned())),
            ],
        );
        made
    }

    /// The same with no resin picked for the plate.
    fn without_resin(test: &str, models: &[&[[[f32; 3]; 2]]]) -> Plate {
        let name = format!("vulcan-issues-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = Folder(folder);
        let data = folder.0.join("data");
        pick_printer(&data);
        save_resin(&data);
        let engine = Engine::new(EngineConfig {
            data,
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
        let kind = KindId::parse(PLATE).unwrap();
        let document = engine.session().editor().document();
        let plate = document.objects_of_kind(&kind).next().unwrap().id();
        let mut made = Plate {
            engine,
            plate,
            models: Vec::new(),
            _folder: folder,
        };
        for (index, boxes) in models.iter().enumerate() {
            let mut mesh = Mesh::default();
            for &[low, high] in *boxes {
                add_box(&mut mesh, low, high);
            }
            let file = made._folder.0.join(format!("model{index}.stl"));
            write_stl(&file, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
            made.run(
                "file.import",
                [("paths", Value::List(vec![Value::Path(file)]))],
            );
            // A model has its size once its steps are worked out.
            let deadline = Instant::now() + Duration::from_secs(300);
            while !made.engine.is_settled() {
                assert!(Instant::now() < deadline, "the import was not worked out");
                made.engine.pump();
                std::thread::sleep(Duration::from_millis(2));
            }
            let kind = KindId::parse(MODEL).unwrap();
            let document = made.engine.session().editor().document();
            let mut all = document.objects_of_kind(&kind).map(|model| model.id());
            let new = all.find(|model| !made.models.contains(model)).unwrap();
            made.models.push(new);
        }
        made
    }

    /// Runs a command and pumps until its job has ended.
    fn run<const N: usize>(&mut self, command: &str, settings: [(&str, Value); N]) {
        let settings = settings.map(|(setting, value)| (name(setting), value));
        self.engine
            .run(&cmd(command), &ParamValues::from(settings), None)
            .unwrap();
        self.pump_until(|engine| {
            let mut jobs = engine.jobs().iter();
            !jobs.any(|job| job.state == JobState::Running)
        });
    }

    fn pump_until(&mut self, done: impl Fn(&Engine) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            self.engine.pump();
            if done(&self.engine) {
                return;
            }
            assert!(Instant::now() < deadline, "the work did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The list once every model is checked as it is.
    fn issues(&mut self) -> Arc<IssueList> {
        let plate = self.plate;
        self.pump_until(|engine| {
            engine.is_settled() && engine.issues(plate).state == CheckState::Ready
        });
        self.engine.issues(plate)
    }
}

/// Saves the resin "Grey", with every value a resin needs.
pub(crate) fn save_resin(data: &std::path::Path) {
    let mut resin = Profile::new(Kind::Resin, "Grey");
    let mut needed = vec![
        ("layer_height".to_owned(), 0.05),
        ("exposure".to_owned(), 2.0),
        ("bottom_exposure".to_owned(), 30.0),
    ];
    for prefix in ["bottom", "normal"] {
        for (what, value) in [
            ("lift_1", 5.0),
            ("lift_1_speed", 1.0),
            ("return_1_speed", 1.0),
        ] {
            needed.push((format!("{prefix}_{what}"), value));
        }
    }
    for (setting, number) in needed {
        let setting = ParamName::new(&setting).unwrap();
        let Value::Number { unit, .. } = resin.values[&setting] else {
            panic!("{} is not a number", setting.as_str());
        };
        let value = Value::Number {
            value: number,
            unit,
        };
        resin.set(&setting, value).unwrap();
    }
    Library::open(&data.join("profiles")).save(resin).unwrap();
}

/// Adds the box from `min` to `max` to `mesh`.
fn add_box(mesh: &mut Mesh, [x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3]) {
    let base = mesh.vertices.len() as u32;
    for z in [z0, z1] {
        let ring = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        mesh.vertices.extend(ring.map(|[x, y]| Vec3::new(x, y, z)));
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

fn of_kind(list: &IssueList, kind: IssueKind) -> &Issue {
    let mut found = list.issues.iter().filter(|issue| issue.kind == kind);
    let issue = found.next();
    assert_eq!(found.next(), None);
    issue.unwrap_or_else(|| panic!("no {kind:?} in {:?}", list.issues))
}

fn words(plate: &Plate, issue: &Issue) -> Vec<String> {
    let registry = plate.engine.session().registry();
    issue
        .fixes
        .iter()
        .map(|fix| registry.text(&fix.label))
        .collect()
}

#[test]
fn an_issue_moves_with_its_model() {
    // A small block over one corner of a slab.
    let slab = [[0.0, 0.0, 0.0], [20.0, 20.0, 2.0]];
    let block = [[2.0, 3.0, 12.0], [7.0, 8.0, 14.0]];
    let mut plate = Plate::new("moves", &[&[slab, block]]);
    let model = plate.models[0];
    let before = plate.issues();
    let island = of_kind(&before, IssueKind::Island);
    assert_eq!(island.layers, Some(240..241));
    assert!(island.holds(240, island.at.truncate()));
    let found = |engine: &Engine| {
        let (_, held) = engine.checks.models().next().unwrap();
        Arc::clone(&held.found)
    };
    let checked = found(&plate.engine);
    let centre = plate.engine.world_box(model).unwrap();
    let centre = (centre.min + centre.max) / 2.0;

    let objects = || Value::RefList(vec![model]);
    let turn = Value::Rotation(DVec3::new(0.0, 0.0, FRAC_PI_2));
    plate.run("object.turn", [("objects", objects()), ("by", turn)]);
    let by = DVec3::new(10.0, 0.0, 0.0);
    plate.run(
        "object.move",
        [("objects", objects()), ("by", Value::Point3(by))],
    );

    let after = plate.engine.issues(plate.plate);
    assert_eq!(after.state, CheckState::Ready);
    assert!(Arc::ptr_eq(&checked, &found(&plate.engine)));
    let moved = of_kind(&after, IssueKind::Island);
    assert_eq!(moved.key, island.key);
    let off = island.at - centre;
    let turned = centre + DVec3::new(-off.y, off.x, off.z) + by;
    assert!(moved.at.distance(turned) < 1e-6, "{} {turned}", moved.at);
    assert!(moved.holds(240, moved.at.truncate()));
    assert!(!moved.holds(240, island.at.truncate()));
}

#[test]
fn a_model_without_supports_is_checked() {
    // A post with a bar on top that reaches 10 mm past it.
    let post = [[0.0, 0.0, 0.0], [2.0, 2.0, 10.0]];
    let bar = [[0.0, 0.0, 10.0], [12.0, 2.0, 12.0]];
    let mut plate = Plate::new("bar", &[&[post, bar]]);

    let list = plate.issues();

    let overhang = of_kind(&list, IssueKind::Overhang);
    assert_eq!(overhang.model, Some(plate.models[0]));
    assert_eq!(
        overhang.layers.as_ref().map(|layers| layers.start),
        Some(200)
    );
    assert_eq!(words(&plate, overhang), ["Support"]);
}

#[test]
fn a_model_at_the_edge_and_one_too_tall_are_listed() {
    let cube = [[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]];
    // The printer is 300 mm high.
    let tower = [[0.0, 0.0, 0.0], [10.0, 10.0, 301.0]];
    let mut plate = Plate::new("room", &[&[cube], &[tower]]);
    let [edge, tall] = [plate.models[0], plate.models[1]];
    let bounds = plate.engine.world_box(edge).unwrap();
    let by = Value::Point3(DVec3::new(-bounds.min.x, 0.0, 0.0));
    plate.run(
        "object.move",
        [("objects", Value::RefList(vec![edge])), ("by", by)],
    );

    let list = plate.issues();

    let bounds = of_kind(&list, IssueKind::Bounds);
    assert_eq!(bounds.model, Some(edge));
    // Five pixels of 285.5 mm across 11520.
    let IssueSize::LengthMm(past) = bounds.size else {
        panic!("{:?}", bounds.size);
    };
    assert!((past - 5.0 * 285.5 / 11520.0).abs() < 1e-4, "{past}");
    assert_eq!(words(&plate, bounds), ["Move inside", "Arrange"]);
    let height = of_kind(&list, IssueKind::Height);
    assert_eq!(height.model, Some(tall));
    assert_eq!(height.size, IssueSize::Layers(20));
    assert_eq!(words(&plate, height), ["Scale to fit"]);
}

#[test]
fn layers_between_two_floating_parts_are_empty() {
    let lower = [[0.0, 0.0, 0.0], [5.0, 5.0, 2.0]];
    let upper = [[0.0, 0.0, 2.5], [5.0, 5.0, 4.5]];
    let mut plate = Plate::new("empty", &[&[lower, upper]]);

    let list = plate.issues();

    let empty = of_kind(&list, IssueKind::Empty);
    assert_eq!(empty.size, IssueSize::Layers(10));
    assert_eq!(empty.layers, Some(40..50));
    assert_eq!(empty.model, None);
    assert_eq!(words(&plate, empty), ["Skip empty"]);
}

/// Makes the call and gives the answer as outside programs read it.
fn read(plate: &mut Plate, function: &str, arguments: Json) -> Json {
    let (sender, receiver) = mpsc::channel();
    let left = plate.engine.answer(PendingCall {
        request: request_from_json(function, &arguments).unwrap(),
        on_reply: Box::new(move |reply| sender.send(reply).unwrap()),
    });
    assert!(left.is_none(), "{function} needs a window");
    receiver.try_recv().unwrap().unwrap().to_json()
}

/// A slab with three small blocks floating over it, each an island. The post beside them leaves no
/// layer between them empty.
const BLOCKS: [[[f32; 3]; 2]; 5] = [
    [[0.0, 0.0, 0.0], [40.0, 10.0, 2.0]],
    [[37.0, 0.0, 0.0], [39.0, 2.0, 18.0]],
    [[2.0, 2.0, 6.0], [7.0, 7.0, 8.0]],
    [[15.0, 2.0, 10.0], [20.0, 7.0, 12.0]],
    [[30.0, 2.0, 14.0], [35.0, 7.0, 16.0]],
];

fn hidden(list: &IssueList) -> Vec<bool> {
    list.issues.iter().map(|issue| issue.hidden).collect()
}

/// The words of the refusal of a command that must not run.
fn refusal(plate: &mut Plate, command: &str) -> String {
    let refused = plate
        .engine
        .run(&cmd(command), &ParamValues::new(), None)
        .unwrap_err();
    let why = refused.message();
    plate.engine.session().registry().text(&why)
}

#[test]
fn a_hidden_issue_stays_hidden_and_undo_shows_it() {
    let mut plate = Plate::new("hide", &[&BLOCKS]);
    let key = plate.issues().issues[1].key.clone();

    plate.run("issue.hide", [("key", Value::Text(key))]);
    assert_eq!(hidden(&plate.issues()), [false, true, false]);
    plate.run("edit.undo", []);
    assert_eq!(hidden(&plate.issues()), [false; 3]);
    plate.run("edit.redo", []);

    let path = plate._folder.0.join("kept.vulcan");
    plate.run("file.save_as", [("path", Value::Path(path.clone()))]);
    plate.run("file.new", []);
    plate.run("file.open", [("path", Value::Path(path))]);
    assert_eq!(hidden(&plate.issues()), [false, true, false]);

    plate.run("issue.show_all", []);
    assert_eq!(hidden(&plate.issues()), [false; 3]);
}

#[test]
fn next_goes_round_and_skips_hidden_ones() {
    let mut plate = Plate::new("next", &[&BLOCKS]);
    let list = plate.issues();
    let keys: Vec<&str> = list.issues.iter().map(|issue| issue.key.as_str()).collect();
    let gone_to = |plate: &mut Plate, command: &str| {
        plate.run(command, []);
        let session = plate.engine.session();
        let view = session.view_state();
        let key = session.issue().unwrap();
        let issue = list.issues.iter().find(|issue| issue.key == key).unwrap();
        let middle = (issue.around.min + issue.around.max) / 2.0;
        assert_eq!(view.cameras[&view.active].target, middle);
        assert_eq!(Some(view.layer), issue.layer);
        keys.iter().position(|&known| known == key).unwrap()
    };

    let forward = [(); 4].map(|()| gone_to(&mut plate, "issue.next"));
    assert_eq!(forward, [0, 1, 2, 0]);
    plate.run("issue.hide", [("key", Value::Text(keys[1].to_owned()))]);
    let forward = [(); 2].map(|()| gone_to(&mut plate, "issue.next"));
    assert_eq!(forward, [2, 0]);
    assert_eq!(gone_to(&mut plate, "issue.previous"), 2);

    for key in [keys[0], keys[2]] {
        plate.run("issue.hide", [("key", Value::Text(key.to_owned()))]);
    }
    assert_eq!(refusal(&mut plate, "issue.next"), "No issues.");
}

#[test]
fn going_to_an_overhang_shows_it_from_below_with_its_model_round_it() {
    // A slab on a pillar: its underside hangs over nothing.
    let table: &[[[f32; 3]; 2]] = &[
        [[8.0, 8.0, 0.0], [12.0, 12.0, 11.0]],
        [[0.0, 0.0, 10.0], [20.0, 20.0, 12.0]],
    ];
    let mut plate = Plate::new("go-to-below", &[table]);
    let issue = of_kind(&plate.issues(), IssueKind::Overhang).clone();
    plate.run("issue.go_to", [("key", Value::Text(issue.key.clone()))]);

    let view = plate.engine.session().view_state();
    let pose = view.cameras[&view.active];
    let Projection::Perspective { fov_y } = pose.projection else {
        panic!("the free camera is in perspective");
    };
    assert!(pose.eye.z < pose.target.z, "seen from below: {pose:?}");
    let look = pose.target - pose.eye;
    let (low, high) = (issue.around.min, issue.around.max);
    for x in [low.x, high.x] {
        for y in [low.y, high.y] {
            for z in [low.z, high.z] {
                let corner = DVec3::new(x, y, z);
                let aside = (corner - pose.eye).angle_between(look);
                assert!(aside <= fov_y / 2.0, "{corner} is out of sight");
            }
        }
    }
    let model = plate.engine.world_box(plate.models[0]).unwrap();
    let seen = look.length() * (fov_y / 2.0).sin();
    assert!(seen >= (model.max - model.min).length() / 4.0, "{seen}");
}

#[test]
fn an_empty_plate_without_a_resin_asks_for_one() {
    let mut made = Plate::without_resin("no-resin-empty", &[]);
    made.pump_until(Engine::is_settled);
    let list = made.engine.issues(made.plate);
    assert_eq!(list.state, CheckState::NoResin);
}

#[test]
fn read_issues_gives_kind_place_and_fixes() {
    let mut plate = Plate::new("read", &[&BLOCKS[..3]]);
    let island = plate.issues().issues[0].clone();

    let answer = read(&mut plate, "read_issues", json!({}));

    assert_eq!(answer["state"], json!("ready"), "{answer}");
    let issue = &answer["issues"][0];
    assert_eq!(issue["key"], json!(island.key), "{issue}");
    assert_eq!(issue["kind"], json!("island"));
    assert_eq!(issue["layers"], json!([120, 120]));
    assert_eq!(issue["at"], json!(island.at.to_array()));
    let area = issue["size"]["area_mm2"].as_f64().unwrap();
    assert!((24.0..26.0).contains(&area), "{area}");
    assert_eq!(issue["fixes"][0]["label"]["text"], json!("Support"));
    assert_eq!(
        issue["fixes"][0]["run"]["command"],
        json!("support.place_under")
    );
}

#[test]
fn without_a_resin_the_list_says_so_and_still_checks_the_room() {
    // The printer is 300 mm high.
    let tower = [[0.0, 0.0, 0.0], [10.0, 10.0, 301.0]];
    let mut plate = Plate::without_resin("no-resin", &[&[tower]]);
    plate.pump_until(|engine| engine.is_settled());

    let list = plate.engine.issues(plate.plate);

    assert_eq!(list.state, CheckState::NoResin);
    let height = of_kind(&list, IssueKind::Height);
    assert_eq!(height.size, IssueSize::LengthMm(1.0));
    let found = read(&mut plate, "read_issues", json!({}));
    assert_eq!(found["state"], json!("no_resin"));
}

/// Presses the button `word` of `issue`.
fn press(plate: &mut Plate, issue: &Issue, word: &str) {
    let at = words(plate, issue).iter().position(|known| known == word);
    press_fix(
        plate,
        &issue.fixes[at.unwrap_or_else(|| panic!("no {word} on {issue:?}"))],
    );
}

/// Presses the button `fix`.
fn press_fix(plate: &mut Plate, fix: &Fix) {
    let FixAct::Run { command, params } = &fix.act else {
        panic!("{fix:?}");
    };
    plate.engine.run(command, params, None).unwrap();
    plate.pump_until(|engine| {
        let mut jobs = engine.jobs().iter();
        !jobs.any(|job| job.state == JobState::Running)
    });
}

fn move_by(plate: &mut Plate, model: ObjectId, by: DVec3) {
    let objects = Value::RefList(vec![model]);
    plate.run(
        "object.move",
        [("objects", objects), ("by", Value::Point3(by))],
    );
}

#[test]
fn empty_layers_that_are_skipped_leave_the_list() {
    let lower = [[0.0, 0.0, 0.0], [5.0, 5.0, 2.0]];
    let upper = [[0.0, 0.0, 2.5], [5.0, 5.0, 4.5]];
    let mut plate = Plate::new("skipped", &[&[lower, upper]]);
    let empty = of_kind(&plate.issues(), IssueKind::Empty).clone();

    press(&mut plate, &empty, "Skip empty");

    let kinds: Vec<IssueKind> = plate
        .issues()
        .issues
        .iter()
        .map(|issue| issue.kind)
        .collect();
    assert!(!kinds.contains(&IssueKind::Empty), "{kinds:?}");
}

#[test]
fn a_model_with_a_failed_step_is_left_out_and_named() {
    let cube = [[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]];
    let post = [[0.0, 0.0, 0.0], [2.0, 2.0, 10.0]];
    let bar = [[0.0, 0.0, 10.0], [12.0, 2.0, 12.0]];
    let mut plate = Plate::new("failed-step", &[&[post, bar]]);
    // A cube with one side missing, which a repair that fills no holes cannot close.
    let mut open = Mesh::default();
    add_box(&mut open, cube[0], cube[1]);
    open.faces.truncate(10);
    let file = plate._folder.0.join("open.stl");
    write_stl(&file, &[(open.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
    let paths = Value::List(vec![Value::Path(file)]);
    plate.run("file.import", [("paths", paths)]);
    let open = {
        let kind = KindId::parse(MODEL).unwrap();
        let document = plate.engine.session().editor().document();
        let mut all = document.objects_of_kind(&kind).map(|model| model.id());
        all.find(|model| !plate.models.contains(model)).unwrap()
    };
    plate.run(
        "step.add",
        [
            ("model", Value::Ref(Some(open))),
            ("kind", Value::Text("step.repair".to_owned())),
        ],
    );
    let repair = {
        let document = plate.engine.session().editor().document();
        *scene::steps_of(document, open).last().unwrap()
    };
    plate.run(
        "step.set",
        [
            ("step", Value::Ref(Some(repair))),
            ("name", Value::Text("fill_holes".to_owned())),
            ("value", Value::Bool(false)),
        ],
    );

    let list = plate.issues();

    assert_eq!(list.unchecked, [open]);
    let overhang = of_kind(&list, IssueKind::Overhang);
    assert_eq!(overhang.model, Some(plate.models[0]));
    assert!(list.issues.iter().all(|issue| issue.model != Some(open)));
}

#[test]
fn a_model_that_waits_for_a_failed_step_is_left_out_and_named() {
    let cube = [[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]];
    let mut plate = Plate::new("waits", &[&[cube]]);
    let waits = plate.models[0];
    // A cube with one side missing, which a repair that fills no holes cannot close.
    let mut open = Mesh::default();
    add_box(&mut open, cube[0], cube[1]);
    open.faces.truncate(10);
    let file = plate._folder.0.join("open.stl");
    write_stl(&file, &[(open.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
    let paths = Value::List(vec![Value::Path(file)]);
    plate.run("file.import", [("paths", paths)]);
    let open = {
        let kind = KindId::parse(MODEL).unwrap();
        let document = plate.engine.session().editor().document();
        let mut all = document.objects_of_kind(&kind).map(|model| model.id());
        all.find(|&model| model != waits).unwrap()
    };
    plate.run(
        "step.add",
        [
            ("model", Value::Ref(Some(open))),
            ("kind", Value::Text("step.repair".to_owned())),
        ],
    );
    let repair = {
        let document = plate.engine.session().editor().document();
        *scene::steps_of(document, open).last().unwrap()
    };
    plate.run(
        "step.set",
        [
            ("step", Value::Ref(Some(repair))),
            ("name", Value::Text("fill_holes".to_owned())),
            ("value", Value::Bool(false)),
        ],
    );
    plate.run(
        "shape.subtract",
        [
            ("model", Value::Ref(Some(waits))),
            ("with", Value::Ref(Some(open))),
        ],
    );

    let list = plate.issues();

    assert_eq!(list.unchecked, [waits]);
}

#[test]
fn support_pressed_twice_leaves_one_supports_step() {
    let post = [[0.0, 0.0, 0.0], [2.0, 2.0, 10.0]];
    let bar = [[0.0, 0.0, 10.0], [12.0, 2.0, 12.0]];
    let mut plate = Plate::new("twice", &[&[post, bar]]);
    let model = plate.models[0];
    let overhang = of_kind(&plate.issues(), IssueKind::Overhang).clone();
    let support = overhang.fixes.iter().find_map(|fix| match &fix.act {
        FixAct::Run { command, params } if command.to_string() == "support.place_under" => {
            Some((command.clone(), params.clone()))
        }
        _ => None,
    });
    let (command, params) = support.expect("an overhang can be supported");

    plate.engine.run(&command, &params, None).unwrap();
    press(&mut plate, &overhang, "Support");
    plate.issues();

    let document = plate.engine.session().editor().document();
    let steps = scene::steps_of(document, model)
        .into_iter()
        .filter(|&id| document.object(id).unwrap().kind().to_string() == scene::SUPPORTS);
    assert_eq!(steps.count(), 1);
}

#[test]
fn a_model_beside_the_plate_has_no_issues_and_hides_no_gap() {
    let lower = [[0.0, 0.0, 0.0], [5.0, 5.0, 2.0]];
    let upper = [[0.0, 0.0, 2.5], [5.0, 5.0, 4.5]];
    // Its post lights every layer of the gap, and its bar overhangs.
    let post = [[0.0, 0.0, 0.0], [2.0, 2.0, 10.0]];
    let bar = [[0.0, 0.0, 10.0], [12.0, 2.0, 12.0]];
    let mut plate = Plate::new("beside", &[&[lower, upper], &[post, bar]]);
    let [gapped, parked] = [plate.models[0], plate.models[1]];
    move_by(&mut plate, parked, DVec3::X * 1000.0);

    let list = plate.issues();

    let empty = of_kind(&list, IssueKind::Empty);
    assert_eq!(empty.layers, Some(40..50));
    assert!(list.issues.iter().all(|issue| issue.model != Some(parked)));
    assert!(plate.engine.world_box(gapped).is_some());
}

#[test]
fn two_issues_at_one_spot_are_hidden_apart() {
    // Two small blocks over a slab, 0.6 mm from each other, with a post past them.
    let slab = [[0.0, 0.0, 0.0], [20.0, 4.0, 2.0]];
    let post = [[18.0, 0.0, 0.0], [20.0, 2.0, 8.0]];
    let one = [[4.5, 0.0, 5.0], [4.9, 0.4, 6.0]];
    let two = [[5.1, 0.0, 5.0], [5.5, 0.4, 6.0]];
    let mut plate = Plate::new("one-spot", &[&[slab, post, one, two]]);
    let list = plate.issues();
    let [first, second] = &list.issues[..] else {
        panic!("{:?}", list.issues);
    };
    assert_ne!(second.key, first.key);

    plate.run("issue.hide", [("key", Value::Text(second.key.clone()))]);

    assert_eq!(hidden(&plate.issues()), [false, true]);
}

#[test]
fn support_leaves_a_model_that_stands_on_the_plate_there() {
    let post = [[0.0, 0.0, 0.0], [2.0, 2.0, 10.0]];
    let bar = [[0.0, 0.0, 10.0], [12.0, 2.0, 12.0]];
    let mut plate = Plate::new("stands", &[&[post, bar]]);
    let model = plate.models[0];
    let overhang = of_kind(&plate.issues(), IssueKind::Overhang).clone();

    press(&mut plate, &overhang, "Support");
    plate.issues();

    let bounds = plate.engine.world_box(model).unwrap();
    assert!(bounds.min.z.abs() < 1e-6, "{}", bounds.min.z);
    let bodies = plate.engine.evaluator().bodies(model, None).unwrap();
    let supports = bodies.supports.as_ref().expect("a support");
    assert!(!supports.set.tips.is_empty());
}

#[test]
fn a_hidden_bounds_issue_returns_once_the_model_moves() {
    let cube = [[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]];
    let mut plate = Plate::new("moved-out", &[&[cube]]);
    let model = plate.models[0];
    let bounds = plate.engine.world_box(model).unwrap();
    move_by(&mut plate, model, DVec3::X * -bounds.min.x);
    let key = of_kind(&plate.issues(), IssueKind::Bounds).key.clone();
    plate.run("issue.hide", [("key", Value::Text(key))]);
    assert_eq!(hidden(&plate.issues()), [true]);

    move_by(&mut plate, model, DVec3::X * -2.0);

    assert_eq!(hidden(&plate.issues()), [false]);
}

/// The words of the problems of `rows`, each with those of its buttons.
fn problem_rows(plate: &Plate, rows: &[ListRow]) -> Vec<(String, Vec<String>)> {
    let registry = plate.engine.session().registry();
    let words = |problem: &Problem| {
        let buttons = problem.fixes.iter().map(|fix| registry.text(&fix.label));
        (registry.text(&problem.text), buttons.collect())
    };
    rows.iter()
        .filter_map(|row| match row {
            ListRow::Problem(problem) => Some(words(problem)),
            _ => None,
        })
        .collect()
}

#[test]
fn problems_stand_before_issues_and_strong_ones_before_weak() {
    // A bowl that pulls like a suction cup, beside a block that floats lower than its hollow.
    let bowl = [
        [[0.0, 0.0, 0.0], [30.0, 30.0, 2.0]],
        [[0.0, 0.0, 2.0], [2.0, 30.0, 8.0]],
        [[28.0, 0.0, 2.0], [30.0, 30.0, 8.0]],
        [[2.0, 0.0, 2.0], [28.0, 2.0, 8.0]],
        [[2.0, 28.0, 2.0], [28.0, 30.0, 8.0]],
        [[30.0, 0.0, 0.0], [32.0, 2.0, 0.5]],
        [[32.0, 0.0, 1.0], [34.0, 2.0, 1.5]],
    ];
    let cube = [[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]];
    let mut plate = Plate::new("order", &[&bowl, &[cube]]);
    // A cube with one side missing.
    let mut open = Mesh::default();
    add_box(&mut open, cube[0], cube[1]);
    open.faces.truncate(10);
    let file = plate._folder.0.join("open.stl");
    write_stl(&file, &[(open.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
    let paths = Value::List(vec![Value::Path(file)]);
    plate.run("file.import", [("paths", paths)]);
    let cube = plate.models[1];
    let bounds = plate.engine.world_box(cube).unwrap();
    move_by(&mut plate, cube, DVec3::X * (-bounds.min.x - 5.0));
    plate.issues();
    plate.pump_until(|engine| engine.problems().len() == 2);

    let rows = plate.engine.list_rows(plate.plate);

    let said: Vec<String> = problem_rows(&plate, &rows)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert_eq!(
        said,
        [
            "model1 sticks out 5.0 mm on the left.",
            "open is not closed: 4 open edges.",
        ]
    );
    assert!(matches!(rows[1], ListRow::Problem(_)), "{rows:?}");
    let issues: Vec<&Issue> = rows
        .iter()
        .filter_map(|row| match row {
            ListRow::Issue(issue) => Some(issue),
            _ => None,
        })
        .collect();
    assert!(issues[0].strong, "{issues:?}");
    assert!(issues[1..].iter().all(|issue| !issue.strong), "{issues:?}");
    // By layers alone the block would stand first.
    assert!(issues[1].layer < issues[0].layer, "{issues:?}");
}

#[test]
fn small_overhangs_are_one_row() {
    // A wall with four ledges, three of them narrow.
    let wall = [[0.0, 0.0, 0.0], [20.0, 2.0, 16.0]];
    let small = |x: f32| [[x, 1.5, 8.0], [x + 0.4, 4.5, 10.0]];
    let big = [[14.0, 1.5, 8.0], [16.0, 6.0, 10.0]];
    let ledges = [wall, small(2.0), small(6.0), small(10.0), big];
    let mut plate = Plate::new("small", &[&ledges]);
    plate.issues();

    let rows = plate.engine.list_rows(plate.plate);

    assert_eq!(rows.len(), 2, "{rows:?}");
    let [ListRow::Issue(large), ListRow::Small(folded)] = &rows[..] else {
        panic!("{rows:?}");
    };
    assert_eq!(folded.len(), 3);
    for _ in 0..2 {
        plate.run("issue.next", []);
        assert_eq!(plate.engine.session().issue(), Some(large.key.as_str()));
    }
    plate.run("issue.show_small", [("on", Value::Bool(true))]);
    assert_eq!(plate.engine.list_rows(plate.plate).len(), 4);
}

#[test]
fn a_model_half_off_the_plate_can_be_moved_inside() {
    let cube = [[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]];
    let mut plate = Plate::new("half-off", &[&[cube]]);
    let model = plate.models[0];
    let bounds = plate.engine.world_box(model).unwrap();
    move_by(&mut plate, model, DVec3::X * (-bounds.min.x - 5.0));
    plate.issues();

    let rows = plate.engine.list_rows(plate.plate);

    // The problem tells what the issue of the bounds would.
    let [ListRow::Problem(problem)] = &rows[..] else {
        panic!("{rows:?}");
    };
    assert_eq!(problem_rows(&plate, &rows)[0].1, ["Move inside", "Arrange"]);
    press_fix(&mut plate, &problem.fixes[0]);
    plate.issues();
    assert_eq!(plate.engine.list_rows(plate.plate), []);
}

#[test]
fn with_only_problems_left_next_points_to_them() {
    let cube = [[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]];
    let mut plate = Plate::new("problems-only", &[&[cube]]);
    let model = plate.models[0];
    let bounds = plate.engine.world_box(model).unwrap();
    move_by(&mut plate, model, DVec3::X * (-bounds.min.x - 5.0));
    plate.issues();

    let said = refusal(&mut plate, "issue.next");

    assert_eq!(said, "See the problems in the list.");
}

#[test]
fn with_only_small_overhangs_left_next_says_so() {
    // A wall with a narrow ledge.
    let wall = [[0.0, 0.0, 0.0], [20.0, 2.0, 16.0]];
    let ledge = [[2.0, 1.5, 8.0], [2.4, 4.5, 10.0]];
    let mut plate = Plate::new("small-only", &[&[wall, ledge]]);
    plate.issues();

    let said = refusal(&mut plate, "issue.next");

    assert_eq!(said, "Only small overhangs are left.");
}

#[test]
fn a_model_too_tall_for_the_printer_can_still_be_scaled_to_fit() {
    // The printer is 300 mm high.
    let tower = [[0.0, 0.0, 0.0], [10.0, 10.0, 301.0]];
    let mut plate = Plate::without_resin("too-tall", &[&[tower]]);
    plate.pump_until(|engine| engine.is_settled());

    let rows = plate.engine.list_rows(plate.plate);

    let [ListRow::Problem(problem)] = &rows[..] else {
        panic!("{rows:?}");
    };
    assert_eq!(problem_rows(&plate, &rows)[0].1, ["Scale to fit"]);
    press_fix(&mut plate, &problem.fixes[0]);
    plate.pump_until(|engine| engine.is_settled());
    assert_eq!(plate.engine.list_rows(plate.plate), []);
}

#[test]
fn read_issues_gives_the_rows_of_the_list_as_it_is_shown() {
    // A bowl that pulls like a suction cup with a floating block beside it, and a wall with a
    // narrow ledge.
    let bowl = [
        [[0.0, 0.0, 0.0], [30.0, 30.0, 2.0]],
        [[0.0, 0.0, 2.0], [2.0, 30.0, 8.0]],
        [[28.0, 0.0, 2.0], [30.0, 30.0, 8.0]],
        [[2.0, 0.0, 2.0], [28.0, 2.0, 8.0]],
        [[2.0, 28.0, 2.0], [28.0, 30.0, 8.0]],
        [[30.0, 0.0, 0.0], [32.0, 2.0, 0.5]],
        [[32.0, 0.0, 1.0], [34.0, 2.0, 1.5]],
    ];
    let wall = [[0.0, 0.0, 0.0], [20.0, 2.0, 16.0]];
    let ledge = [[2.0, 1.5, 8.0], [2.4, 4.5, 10.0]];
    let mut plate = Plate::new("read-rows", &[&bowl, &[wall, ledge]]);
    plate.issues();

    let answer = read(&mut plate, "read_issues", json!({}));

    let issues = answer["issues"].as_array().unwrap();
    let of = |key: &Json| issues.iter().find(|issue| issue["key"] == *key).unwrap();
    let rows = answer["rows"].as_array().unwrap();
    let (small, single) = rows.split_last().unwrap();
    assert_eq!(of(&single[0]["issue"])["strong"], json!(true), "{rows:?}");
    assert_eq!(of(&single[1]["issue"])["strong"], json!(false), "{rows:?}");
    assert_eq!(small["small"].as_array().unwrap().len(), 1, "{rows:?}");
    assert_eq!(of(&small["small"][0])["kind"], json!("overhang"));
    assert_eq!(answer["show_small"], json!(false));
    for row in &single[..2] {
        plate.run("issue.next", []);
        assert_eq!(json!(plate.engine.session().issue()), row["issue"]);
    }
    plate.run("issue.show_small", [("on", Value::Bool(true))]);
    let opened = read(&mut plate, "read_issues", json!({}));
    assert_eq!(opened["show_small"], json!(true));
    let rows = opened["rows"].as_array().unwrap();
    assert!(rows.iter().all(|row| row["issue"].is_string()), "{rows:?}");
}

#[test]
fn a_closed_issue_is_no_longer_chosen() {
    let mut plate = Plate::new("close", &[&BLOCKS]);
    let model = plate.models[0];
    plate.issues();
    plate.run("issue.next", []);

    plate.run("issue.close", []);

    assert_eq!(plate.engine.session().issue(), None);
    assert_eq!(refusal(&mut plate, "issue.close"), "No issue is open.");
    // A model chosen in its stead closes it too.
    plate.run("issue.next", []);
    plate.run("select.set", [("objects", Value::RefList(vec![model]))]);
    assert_eq!(plate.engine.session().issue(), None);
    // So does its going, when no other takes its place.
    plate.run("issue.next", []);
    plate.run("object.delete", [("objects", Value::RefList(vec![model]))]);
    plate.engine.pump();
    assert_eq!(plate.engine.session().issue(), None);
}
