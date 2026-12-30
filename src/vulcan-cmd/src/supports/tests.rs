// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use serde_json::{Map, Value as Json};
use vulcan_geom::Mesh;
use vulcan_graph::project::value_to_json;
use vulcan_graph::scene::EDIT_SUPPORTS;
use vulcan_graph::scene::{self, MODEL, SUPPORTS};
use vulcan_graph::{BodyRole, Item, KindId, ObjectId, ParamValues, Value, built_in_name as name};
use vulcan_io::write_stl;
use vulcan_profile::Kind;
use vulcan_support::{EditState, SupportSet};
use vulcan_task::PoolConfig;

use crate::FixAct;
use crate::JobState;
use crate::engine::{Engine, EngineConfig};
use crate::fixtures::{cmd, pick_printer};
use crate::profiles::{SharedLibrary, lock};

/// An engine that holds a 10 mm cube, and the library its support commands use.
/// Its folder is moved to the recycle bin at the end.
pub(super) struct Bench {
    folder: PathBuf,
    library: SharedLibrary,
    pub(super) engine: Engine,
}

impl Bench {
    pub(super) fn new(test: &str) -> Bench {
        let cube = [(Vec3::ZERO, Vec3::splat(10.0))];
        Bench::holding(test, &cube)
    }

    /// An engine that holds one model of boxes, each from its lowest to its highest corner.
    pub(super) fn holding(test: &str, boxes: &[(Vec3, Vec3)]) -> Bench {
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

    pub(super) fn model(&self) -> ObjectId {
        let kind = KindId::parse(MODEL).unwrap();
        let document = self.engine.session().editor().document();
        document.objects_of_kind(&kind).next().unwrap().id()
    }

    /// Runs a command and pumps until its job and all steps have ended.
    pub(super) fn run(&mut self, command: &str, settings: &[(&str, Value)]) {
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

    pub(super) fn pump_until(&mut self, done: impl Fn(&Engine) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(300);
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
    pub(super) fn add_step(&mut self, kind: &str) -> ObjectId {
        let model = Value::Ref(Some(self.model()));
        let asked = Value::Text(kind.to_owned());
        self.run("step.add", &[("model", model), ("kind", asked)]);
        let document = self.engine.session().editor().document();
        // A new step goes before the model's own Place.
        scene::steps_of(document, self.model())
            .into_iter()
            .rfind(|&step| document.object(step).unwrap().kind().to_string() == kind)
            .unwrap()
    }

    /// Adds an item of `kind` with `values` to the list `setting` of `step`.
    pub(super) fn add_item(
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
    pub(super) fn close(self) {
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
        origin: 0,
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
fn a_hand_edit_keeps_its_type_under_a_list_without_it() {
    let mut bench = Bench::new("keep-type");
    let models = Value::RefList(vec![bench.model()]);
    bench.run("support.add", &[("models", models)]);
    let step = ("step", Value::Ref(bench.supports_step()));
    let text = |text: &str| Value::Text(text.to_owned());
    // The first rule is the only one that names the heavy type.
    let first = [
        step.clone(),
        ("setting", text("rules")),
        ("item", Value::Int(1)),
    ];
    bench.run("step.remove_item", &first);
    bench.run(
        "support.save_rules",
        &[step.clone(), ("name", text("Plain"))],
    );
    bench.run(
        "support.use_rules",
        &[step.clone(), ("name", text("Starting rules"))],
    );
    bench.run(
        "support.place",
        &[("spot", under(5.0, 5.0, 0.0)), ("type", text("Heavy"))],
    );

    bench.run("support.use_rules", &[step, ("name", text("Plain"))]);

    let set = bench.description();
    assert!(set.types.iter().any(|size| size.name == "Heavy"));
    assert_eq!(set.edits.len(), 1);
    assert_eq!(set.edits[0].state, EditState::Held);
    bench.close();
}

#[test]
fn a_rule_added_to_a_step_without_types_brings_its_type() {
    let mut bench = Bench::new("add-rule");
    // The step a first hand edit makes holds no rules and no types.
    bench.run("support.place", &[("spot", under(5.0, 5.0, 0.0))]);
    assert!(bench.types().is_empty());
    let text = |text: &str| Value::Text(text.to_owned());

    bench.run(
        "step.add_item",
        &[
            ("step", Value::Ref(bench.supports_step())),
            ("setting", text("rules")),
            ("kind", text("islands")),
            ("values", text("{}")),
        ],
    );

    let names: Vec<_> = bench
        .types()
        .iter()
        .map(|item| item.values[&name("name")].clone())
        .collect();
    assert_eq!(names, [text("Medium")]);
    let model = bench.model();
    let step = bench.supports_step();
    let made = bench
        .engine
        .evaluator()
        .supports(model, step)
        .unwrap()
        .unwrap();
    assert!(made.set.rules[0].tips > 0);
    bench.close();
}

#[test]
fn saving_rules_replaces_only_the_list_of_the_step() {
    let mut bench = Bench::new("save-rules");
    let models = Value::RefList(vec![bench.model()]);
    bench.run("support.add", &[("models", models)]);
    let step = ("step", Value::Ref(bench.supports_step()));
    let save = [step.clone(), ("name", Value::Text("Mine".to_owned()))];
    bench.run("support.save_rules", &save);
    bench.run("support.save_rules", &save);
    let other = ("name", Value::Text("Starting rules".to_owned()));
    bench.run("support.use_rules", &[step, other]);

    let settings = save.map(|(id, value)| (name(id), value));
    let refused = bench.engine.run(
        &cmd("support.save_rules"),
        &ParamValues::from(settings),
        None,
    );

    let registry = bench.engine.session().registry();
    let why = refused.unwrap_err().message();
    assert_eq!(
        registry.text(&why),
        "There is already a profile called Mine."
    );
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

/// The place on the cube's underside at `x`, `y`, facing down.
fn cube_under(x: f64, y: f64) -> Value {
    under(x, y, 0.0)
}

/// A table top of 30 x 20 mm on a leg in its middle, with a block just under one half of it.
fn table_with_a_block() -> [(Vec3, Vec3); 3] {
    [
        (Vec3::new(-15.0, -10.0, 20.0), Vec3::new(15.0, 10.0, 22.0)),
        (Vec3::new(-2.0, -2.0, 0.0), Vec3::new(2.0, 2.0, 20.0)),
        (Vec3::new(3.0, -10.0, 0.0), Vec3::new(15.0, 10.0, 19.9)),
    ]
}

impl Bench {
    /// The last Edit supports step of the model.
    fn edit_step(&self) -> Option<ObjectId> {
        let document = self.engine.session().editor().document();
        scene::steps_of(document, self.model())
            .into_iter()
            .rfind(|&step| document.object(step).unwrap().kind().to_string() == EDIT_SUPPORTS)
    }

    /// The state of each hand edit of the model.
    fn states(&self) -> Vec<EditState> {
        self.description()
            .edits
            .iter()
            .map(|edit| edit.state)
            .collect()
    }

    fn switch_off(&mut self, step: ObjectId) {
        let step = ("step", Value::Ref(Some(step)));
        self.run("step.set_on", &[step, ("on", Value::Bool(false))]);
    }
}

#[test]
fn hand_supports_stay_when_the_supports_step_is_off() {
    let mut bench = Bench::new("off");
    let models = Value::RefList(vec![bench.model()]);
    bench.run("support.add", &[("models", models)]);
    let tip = bench.description().tips[0].spot;
    let spot = Value::Spot {
        at: tip.at,
        facing: tip.facing,
        origin: tip.origin,
    };
    bench.run(
        "support.remove",
        &[("spots", Value::List(vec![spot.clone()]))],
    );
    bench.run("support.place", &[("spot", spot)]);

    let supports = bench.supports_step().unwrap();
    bench.switch_off(supports);

    assert_eq!(bench.description().tips.len(), 1);
    let [remove, add] = bench.states()[..] else {
        panic!("{:?}", bench.states());
    };
    assert!(matches!(remove, EditState::Lost { .. }), "{remove:?}");
    assert_eq!(add, EditState::Held);

    // Off or gone, a tilt still goes under the supports, and the model rests at their lift.
    let models = Value::RefList(vec![bench.model()]);
    for gone in [false, true] {
        if gone {
            bench.run("step.remove", &[("step", Value::Ref(Some(supports)))]);
        }
        let before = bench.description();
        bench.transform("object.turn", Value::Rotation(DVec3::new(0.05, 0.0, 0.0)));
        bench.run("object.drop", &[("objects", models.clone())]);
        assert!(!Arc::ptr_eq(&before, &bench.description()));
        let lowest = bench.lowest_mm();
        assert!((lowest - 5.0).abs() < 1e-4, "{lowest}");
    }
    bench.close();
}

#[test]
fn re_place_moves_the_target_of_a_move_of_an_added_support() {
    let mut bench = Bench::new("replace");
    bench.run("support.place", &[("spot", cube_under(3.0, 3.0))]);
    let step = bench.edit_step().unwrap();
    let moved = ParamValues::from([
        (name("spot"), cube_under(3.0, 3.0)),
        (name("to"), cube_under(30.0, 3.0)),
    ]);
    bench.add_item(step, "edits", "move_tip", &moved);
    assert_ne!(bench.states()[1], EditState::Held);

    let settings = [
        ("step", Value::Ref(Some(step))),
        ("item", Value::Int(2)),
        ("spot", cube_under(7.0, 7.0)),
    ];
    bench.run("support.re_place", &settings);

    assert_eq!(bench.states(), [EditState::Held; 2]);
    let at = bench.description().tips[0].spot.at;
    assert!(at.distance(DVec3::new(7.0, 7.0, 0.0)) < 1e-3, "{at}");
    bench.close();
}

#[test]
fn removing_a_lost_entry_leaves_what_the_edit_did() {
    let mut bench = Bench::new("entry");
    bench.run("support.place", &[("spot", cube_under(3.0, 3.0))]);
    bench.run("support.place", &[("spot", cube_under(7.0, 7.0))]);
    let step = bench.edit_step().unwrap();
    let spots = vec![cube_under(3.0, 3.0), cube_under(30.0, 3.0)];
    let removed = ParamValues::from([(name("spots"), Value::List(spots))]);
    bench.add_item(step, "edits", "remove", &removed);

    let problems = bench.engine.problems();
    let registry = bench.engine.session().registry();
    let lost = problems
        .iter()
        .find(|problem| registry.text(&problem.text).contains("lost"))
        .expect("the lost entry is a problem");
    let Some(FixAct::Run { command, params }) = lost.fixes.last().map(|fix| fix.act.clone()) else {
        panic!("{lost:?}");
    };
    bench.engine.run(&command, &params, None).unwrap();
    bench.pump_until(|engine| engine.evaluator().is_settled());

    assert_eq!(bench.states(), [EditState::Held; 3]);
    assert_eq!(bench.description().tips.len(), 1);
    bench.close();
}

#[test]
fn islands_are_not_said_to_be_none_before_a_check() {
    let mut bench = Bench::new("unchecked");
    let model = ("model", Value::Ref(Some(bench.model())));
    let settings = ParamValues::from([(name(model.0), model.1)]);

    let refused = bench
        .engine
        .run(&cmd("support.next_island"), &settings, None);

    let why = refused.unwrap_err().message();
    assert_eq!(
        bench.engine.session().registry().text(&why),
        "Add supports to have the model checked for islands."
    );
    bench.close();
}

#[test]
fn a_support_placed_with_the_edit_step_off_is_made() {
    let mut bench = Bench::new("stepoff");
    bench.run("support.place", &[("spot", cube_under(3.0, 3.0))]);
    let off = bench.edit_step().unwrap();
    bench.switch_off(off);

    bench.run("support.place", &[("spot", cube_under(7.0, 7.0))]);

    assert_ne!(bench.edit_step(), Some(off));
    assert_eq!(bench.description().tips.len(), 1);
    bench.close();
}

#[test]
fn a_support_with_no_room_is_not_recorded() {
    let mut bench = Bench::holding("noroom", &table_with_a_block());
    bench.run("support.place", &[("spot", under(9.0, 0.0, 20.0))]);
    assert_eq!(bench.supports_step(), None);

    bench.run("support.place", &[("spot", under(-9.0, 0.0, 20.0))]);
    let spots = Value::List(vec![under(-9.0, 0.0, 20.0)]);
    bench.run("support.mirror", &[("spots", spots)]);

    assert_eq!(bench.states(), [EditState::Held]);
    let registry = bench.engine.session().registry();
    let said: Vec<String> = bench
        .engine
        .jobs()
        .iter()
        .flat_map(|job| &job.said)
        .map(|said| registry.text(said))
        .collect();
    assert_eq!(said, ["1 of 1 have no room on the other side."]);
    bench.close();
}

#[test]
fn confirm_keeps_the_support_that_an_edit_followed_to() {
    let mut bench = Bench::new("follow");
    let models = Value::RefList(vec![bench.model()]);
    bench.run("support.add", &[("models", models)]);
    bench.run("support.place", &[("spot", cube_under(3.0, 3.0))]);
    let step = bench.edit_step().unwrap();
    let tip = bench.description().tips[0].spot;
    let beside = Value::Spot {
        at: tip.at + DVec3::X,
        facing: tip.facing,
        origin: tip.origin,
    };
    let removed = ParamValues::from([(name("spots"), Value::List(vec![beside]))]);
    bench.add_item(step, "edits", "remove", &removed);
    assert!(matches!(bench.states()[1], EditState::Moved { .. }));

    let settings = [("step", Value::Ref(Some(step))), ("item", Value::Int(2))];
    bench.run("support.confirm", &settings);

    assert_eq!(bench.states(), [EditState::Held; 2]);
    bench.close();
}

#[test]
fn an_added_support_is_confirmed_with_no_supports_step_before_it() {
    let mut bench = Bench::new("confirm-off");
    let off_the_face = Value::Spot {
        at: DVec3::new(3.0, 3.0, -0.2),
        facing: -DVec3::Z,
        origin: 0,
    };
    bench.run("support.place", &[("spot", off_the_face)]);
    let supports = bench.supports_step().unwrap();
    bench.switch_off(supports);
    assert!(matches!(bench.states()[0], EditState::Moved { .. }));

    let step = Value::Ref(bench.edit_step());
    bench.run(
        "support.confirm",
        &[("step", step), ("item", Value::Int(1))],
    );

    assert_eq!(bench.states(), [EditState::Held]);
    bench.close();
}

/// A slab of 40 by 20 by 4 mm.
pub(super) const SLAB: [(Vec3, Vec3); 1] = [(Vec3::ZERO, Vec3::new(40.0, 20.0, 4.0))];

/// The value a command takes for the ends of a fin under `SLAB`, both at `y`.
fn fin_under(y: f64, from: f64, to: f64) -> [Value; 2] {
    [under(from, y, 0.0), under(to, y, 0.0)]
}

impl Bench {
    /// How far along x and across y the ends of each fin are, in imported coordinates.
    fn fin_places(&self) -> Vec<[(f64, f64); 2]> {
        let set = self.description();
        set.fins
            .iter()
            .map(|fin| fin.ends.map(|end| (end.at.x, end.at.y)))
            .collect()
    }

    /// The edits of the Edit supports step.
    fn edits(&self) -> (ObjectId, Vec<Item>) {
        let document = self.engine.session().editor().document();
        let step = scene::steps_of(document, self.model())
            .into_iter()
            .find_map(|step| {
                document
                    .object(step)
                    .filter(|step| step.kind().to_string() == EDIT_SUPPORTS)
            })
            .unwrap();
        match step.value(&name("edits")) {
            Some(Value::Items(edits)) => (step.id(), edits.clone()),
            other => panic!("{other:?}"),
        }
    }

    fn draw_fin(&mut self, [first, second]: [Value; 2]) {
        self.run("support.place_fin", &[("first", first), ("second", second)]);
    }
}

#[test]
fn a_fin_is_drawn_stretched_moved_and_removed_by_commands() {
    let mut bench = Bench::holding("fin-commands", &SLAB);
    let drawn = fin_under(6.0, 8.0, 20.0);
    let stretched = fin_under(6.0, 8.0, 32.0);
    let moved = fin_under(11.0, 8.0, 32.0);
    let shift = |bench: &mut Bench, from: &[Value; 2], to: &[Value; 2]| {
        let settings = [
            ("first", from[0].clone()),
            ("second", from[1].clone()),
            ("to_first", to[0].clone()),
            ("to_second", to[1].clone()),
        ];
        bench.run("support.move_fin", &settings);
    };

    bench.draw_fin(drawn.clone());
    assert_eq!(bench.fin_places(), [[(8.0, 6.0), (20.0, 6.0)]]);
    shift(&mut bench, &drawn, &stretched);
    assert_eq!(bench.fin_places(), [[(8.0, 6.0), (32.0, 6.0)]]);
    shift(&mut bench, &stretched, &moved);
    assert_eq!(bench.fin_places(), [[(8.0, 11.0), (32.0, 11.0)]]);
    // The second move changes the first one's edit.
    let (_, edits) = bench.edits();
    let kinds: Vec<&str> = edits.iter().map(|edit| edit.kind.as_str()).collect();
    assert_eq!(kinds, ["add_fin", "move_fin"]);
    // The moved fin is still the chosen one, which the removal takes.
    bench.run("support.remove", &[]);
    assert!(bench.fin_places().is_empty());

    for _ in 0..3 {
        bench.run("edit.undo", &[]);
    }
    assert_eq!(bench.fin_places(), [[(8.0, 6.0), (20.0, 6.0)]]);
    bench.run("edit.undo", &[]);
    assert_eq!(bench.supports_step(), None);
    bench.close();
}

#[test]
fn mirror_and_delete_take_tips_and_fins_together() {
    let mut bench = Bench::holding("fin-mirror", &SLAB);
    let [first, second] = fin_under(6.0, 5.0, 15.0);
    bench.draw_fin([first.clone(), second.clone()]);
    let tip = under(5.0, 14.0, 0.0);
    bench.run("support.place", &[("spot", tip.clone())]);
    // One end alone names no fin, and is not taken as "the chosen ones".
    let one_end = ParamValues::from([(name("fins"), Value::List(vec![first.clone()]))]);
    let refused = bench.engine.run(&cmd("support.remove"), &one_end, None);
    let registry = bench.engine.session().registry();
    assert_eq!(
        registry.text(&refused.unwrap_err().message()),
        "A fin is named by its two ends."
    );
    let both = [
        ("spots", Value::List(vec![tip])),
        ("fins", Value::List(vec![first, second])),
    ];
    bench.run("support.select", &both);

    bench.run("support.mirror", &[]);

    assert_eq!(bench.description().tips.len(), 2);
    assert_eq!(bench.fin_places().len(), 2);
    // What was chosen stays chosen: the originals.
    bench.run("support.remove", &[]);
    let set = bench.description();
    assert_eq!(set.tips.len(), 1);
    assert!((set.tips[0].spot.at.x - 35.0).abs() < 1e-4);
    assert_eq!(bench.fin_places(), [[(35.0, 6.0), (25.0, 6.0)]]);
    bench.close();
}

#[test]
fn a_selected_fin_of_a_rule_stays_selected() {
    let mut bench = Bench::holding("fin-rule", &SLAB);
    let models = Value::RefList(vec![bench.model()]);
    bench.run("support.add", &[("models", models)]);
    let step = bench.supports_step().unwrap();
    let step_value = ("step", Value::Ref(Some(step)));
    let text = |text: &str| Value::Text(text.to_owned());
    let none = Value::Items(Vec::new());
    bench.run(
        "step.set",
        &[step_value.clone(), ("name", text("rules")), ("value", none)],
    );
    let shape = ParamValues::from([(name("shape"), Value::Choice("fin".to_owned()))]);
    bench.add_item(step, "rules", "islands", &shape);
    let ends = bench.description().fins[1].ends;
    let chosen = ends.map(|end| Value::Spot {
        at: end.at,
        facing: end.facing,
        origin: end.origin,
    });
    bench.run("support.select", &[("fins", Value::List(chosen.to_vec()))]);
    // Whether the one chosen fin is a fin of the model.
    let stays = |bench: &Bench| {
        let chosen = &bench.engine.session().supports().fins;
        let set = bench.description();
        chosen.len() == 1 && set.fins.iter().any(|fin| fin.ends == chosen[0])
    };

    bench.run(
        "step.set",
        &[
            step_value.clone(),
            ("name", text("lift")),
            ("value", Value::mm(8.0)),
        ],
    );
    assert!(stays(&bench));

    // A wider spacing lays the fins at other places.
    bench.run(
        "step.set_item",
        &[
            step_value,
            ("setting", text("rules")),
            ("item", Value::Int(1)),
            ("name", text("spacing")),
            ("value", Value::mm(5.0)),
        ],
    );
    assert!(stays(&bench));
    bench.close();
}

#[test]
fn confirm_and_remove_lost_keep_to_the_fins_of_an_edit() {
    let mut bench = Bench::holding("fin-kept", &SLAB);
    let drawn = fin_under(6.0, 8.0, 20.0);
    bench.draw_fin(drawn.clone());
    let (step, _) = bench.edits();
    let confirm = |bench: &mut Bench, item: i64| {
        let step = ("step", Value::Ref(Some(step)));
        bench.run("support.confirm", &[step, ("item", Value::Int(item))]);
    };
    // A fin whose ends are a little off the surface, and a removal that names the first fin and
    // one that is not there.
    let [first, second] = [under(8.0, 12.0, -0.2), under(20.0, 12.0, -0.2)];
    let values = ParamValues::from([
        (name("first"), first),
        (name("second"), second),
        (name("type"), Value::Text("Medium".to_owned())),
    ]);
    bench.add_item(step, "edits", "add_fin", &values);
    let mut named = drawn.to_vec();
    named.extend(fin_under(16.0, 8.0, 20.0).map(|end| match end {
        Value::Spot { at, facing, origin } => Value::Spot {
            at: at - DVec3::Z * 3.0,
            facing,
            origin,
        },
        other => other,
    }));
    let values = ParamValues::from([(name("fins"), Value::List(named))]);
    bench.add_item(step, "edits", "remove", &values);
    let state = |bench: &Bench, item: u32| {
        let set = bench.description();
        set.edits
            .iter()
            .find(|edit| edit.edit == item)
            .unwrap()
            .state
    };
    assert!(matches!(state(&bench, 2), EditState::Moved { .. }));

    confirm(&mut bench, 2);
    confirm(&mut bench, 3);

    assert_eq!(state(&bench, 2), EditState::Held);
    let fins = |bench: &Bench| match bench.edits().1[2].values.get(&name("fins")) {
        Some(Value::List(spots)) => spots.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(fins(&bench)[..2], drawn);

    let step = ("step", Value::Ref(Some(step)));
    bench.run("support.remove_lost", &[step, ("item", Value::Int(3))]);

    assert_eq!(fins(&bench), drawn);
    assert_eq!(state(&bench, 3), EditState::Held);
    bench.close();
}

/// A frame of 40 by 40 by 3 mm with sides 5 mm wide, under which a rule's fin runs in a ring.
fn square_frame() -> [(Vec3, Vec3); 4] {
    [
        (Vec3::new(0.0, 0.0, 0.0), Vec3::new(40.0, 5.0, 3.0)),
        (Vec3::new(0.0, 35.0, 0.0), Vec3::new(40.0, 40.0, 3.0)),
        (Vec3::new(0.0, 5.0, 0.0), Vec3::new(5.0, 35.0, 3.0)),
        (Vec3::new(35.0, 5.0, 0.0), Vec3::new(40.0, 35.0, 3.0)),
    ]
}

#[test]
fn a_fin_that_runs_in_a_ring_is_neither_moved_nor_mirrored() {
    let mut bench = Bench::holding("fin-ring", &square_frame());
    let models = Value::RefList(vec![bench.model()]);
    bench.run("support.add", &[("models", models)]);
    let step = bench.supports_step().unwrap();
    let none = Value::Items(Vec::new());
    let settings = [
        ("step", Value::Ref(Some(step))),
        ("name", Value::Text("rules".to_owned())),
        ("value", none),
    ];
    bench.run("step.set", &settings);
    let shape = ParamValues::from([(name("shape"), Value::Choice("fin".to_owned()))]);
    bench.add_item(step, "rules", "islands", &shape);
    let ring = |bench: &Bench| {
        let set = bench.description();
        let ring = set.fins.iter().find(|fin| fin.ends[0].at == fin.ends[1].at);
        ring.map(|fin| {
            (
                fin.ends,
                set.groups[usize::from(fin.group)].size.name.clone(),
            )
        })
    };
    let (ends, _) = ring(&bench).expect("a fin runs in a ring");
    let [first, second] = ends.map(|end| Value::Spot {
        at: end.at,
        facing: end.facing,
        origin: end.origin,
    });
    let fins = ("fins", Value::List(vec![first.clone(), second.clone()]));

    let settings = [
        ("first", first.clone()),
        ("second", second.clone()),
        ("to_first", first),
        ("to_second", second),
    ];
    bench.run("support.move_fin", &settings);
    let jobs = bench.engine.jobs();
    let why = jobs.iter().find_map(|job| match &job.state {
        JobState::Failed(why) => Some(why),
        _ => None,
    });
    let registry = bench.engine.session().registry();
    assert_eq!(
        registry.text(why.expect("the move is refused")),
        "A fin that runs in a ring cannot be moved. Delete it and draw new ones."
    );
    let asked = ParamValues::from([(name(fins.0), fins.1.clone())]);
    let refused = bench.engine.run(&cmd("support.mirror"), &asked, None);
    assert_eq!(
        bench
            .engine
            .session()
            .registry()
            .text(&refused.unwrap_err().message()),
        "A fin that runs in a ring cannot be mirrored. Delete it and draw new ones."
    );

    bench.run("support.select", std::slice::from_ref(&fins));
    assert_eq!(bench.engine.session().supports().fins, [ends]);
    bench.run(
        "support.set_type",
        &[fins.clone(), ("type", Value::Text("Heavy".to_owned()))],
    );
    assert_eq!(ring(&bench).expect("the ring stands").1, "Heavy");
    bench.run("support.remove", &[fins]);
    assert_eq!(ring(&bench), None);
    bench.close();
}

#[test]
fn re_place_gives_a_lost_drawn_fin_its_ends() {
    let mut bench = Bench::holding("fin-replace", &SLAB);
    bench.draw_fin(fin_under(6.0, 8.0, 20.0));
    let (step, _) = bench.edits();
    // A fin beside the slab, where there is no surface.
    let [first, second] = fin_under(30.0, 8.0, 20.0);
    let values = ParamValues::from([
        (name("first"), first),
        (name("second"), second),
        (name("type"), Value::Text("Medium".to_owned())),
    ]);
    bench.add_item(step, "edits", "add_fin", &values);
    assert!(matches!(bench.states()[1], EditState::Lost { .. }));

    for spot in fin_under(12.0, 8.0, 20.0) {
        let item = ("item", Value::Int(2));
        let step = ("step", Value::Ref(Some(step)));
        bench.run("support.re_place", &[step, item, ("spot", spot)]);
    }

    assert_eq!(bench.states(), [EditState::Held; 2]);
    assert_eq!(bench.fin_places()[1], [(8.0, 12.0), (20.0, 12.0)]);
    bench.close();
}
