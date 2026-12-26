// SPDX-License-Identifier: AGPL-3.0-only
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::anchor::AnchorState;
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, StepTypes, Work,
};
use vulcan_graph::{
    Bodies, BodyRole, Catalog, GestureId, Item, KindId, KindSchema, ObjectId, ParamSchema,
    ParamValues, Value, built_in_name as name, copies,
};
use vulcan_io::write_stl;
use vulcan_task::PoolConfig;

use crate::engine::{Engine, EngineConfig};
use crate::steps::register_kind;
use crate::{CommandError, CommandId, JobState, Mod, Registrar, RegistryError};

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

/// An engine with one imported model for each box, in the order given.
struct Scene {
    engine: Engine,
    models: Vec<ObjectId>,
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

fn point(x: f64, y: f64, z: f64) -> Value {
    Value::Point3(DVec3::new(x, y, z))
}

fn link(model: ObjectId) -> Value {
    Value::Ref(Some(model))
}

fn one(value: Value) -> Value {
    Value::List(vec![value])
}

/// The place `at` of an imported surface that faces `facing`.
fn spot(at: Vec3, facing: DVec3) -> Value {
    Value::Spot {
        at: at.as_dvec3(),
        facing,
        origin: 0,
    }
}

impl Scene {
    fn new(test: &str, sizes: &[Vec3]) -> Scene {
        Scene::with(test, sizes, Vec::new(), Vec::new())
    }

    /// The same, in an engine that has the mods and step types given besides its own.
    fn with(
        test: &str,
        sizes: &[Vec3],
        mods: Vec<Box<dyn Mod>>,
        steps: Vec<Arc<dyn StepType>>,
    ) -> Scene {
        let name = format!("vulcan-shape-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = Folder(folder);
        let engine = Engine::new(EngineConfig {
            data: folder.0.join("data"),
            pool: PoolConfig {
                workers: 2,
                screen_workers: 0,
            },
            memory_limit_bytes: None,
            mods,
            steps,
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

    fn start(&mut self, command: &str, params: &[(&str, Value)]) -> Result<(), CommandError> {
        let params = params
            .iter()
            .map(|(id, value)| (name(id), value.clone()))
            .collect();
        let command = CommandId::parse(command).unwrap();
        self.engine.run(&command, &params, None).map(drop)
    }

    /// Runs a command and pumps until its job and all steps have ended.
    fn run(&mut self, command: &str, params: &[(&str, Value)]) {
        self.start(command, params).unwrap();
        self.settle();
    }

    /// The sentence with which the command is refused.
    fn refused(&mut self, command: &str, params: &[(&str, Value)]) -> String {
        let error = self.start(command, params).unwrap_err();
        let registry = self.engine.session().registry();
        registry.text(&error.message())
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(60);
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

    fn all(&self) -> Vec<ObjectId> {
        let kind = KindId::parse(MODEL).unwrap();
        let document = self.engine.session().editor().document();
        document
            .objects_of_kind(&kind)
            .map(|model| model.id())
            .collect()
    }

    fn entries(&self) -> usize {
        self.engine.session().editor().history().undo_len()
    }

    fn end(&self, model: ObjectId) -> DAffine3 {
        self.engine.evaluator().frames().end(model)
    }

    fn value(&self, record: ObjectId, setting: &str) -> Option<Value> {
        let document = self.engine.session().editor().document();
        document.object(record)?.value(&name(setting)).cloned()
    }

    fn last_of(&self, model: ObjectId, kind: &str) -> ObjectId {
        let document = self.engine.session().editor().document();
        scene::steps_of(document, model)
            .into_iter()
            .rev()
            .find(|&step| document.object(step).unwrap().kind().to_string() == kind)
            .unwrap()
    }

    /// The volume the parts of the model enclose, mm3 in its own coordinates.
    fn volume(&self, model: ObjectId) -> f64 {
        let bodies = self.engine.evaluator().bodies(model, None).unwrap();
        bodies
            .bodies
            .iter()
            .filter(|body| body.role == BodyRole::Part)
            .map(|body| {
                (0..body.mesh.faces.len())
                    .map(|face| {
                        let [a, b, c] = body.mesh.corners(face).map(Vec3::as_dvec3);
                        a.dot(b.cross(c)) / 6.0
                    })
                    .sum::<f64>()
            })
            .sum()
    }

    /// Moves `model` so that the middle of its box lies `from` away from that of `other`.
    fn put(&mut self, model: ObjectId, other: ObjectId, from: DVec3) {
        let middle = |scene: &Scene, id| scene.engine.world_box(id).unwrap().centre();
        let by = middle(self, other) + from - middle(self, model);
        let objects = ("objects", Value::RefList(vec![model]));
        self.run("object.move", &[objects, ("by", Value::Point3(by))]);
    }

    /// Closes the engine, which waits for what it still writes into the folder.
    fn close(self) {
        self.engine.close().unwrap();
    }
}

/// A 20 mm block with a 6 mm peg, 30 mm long, standing 10 mm out of its top.
fn pegged(test: &str) -> (Scene, ObjectId, ObjectId) {
    let mut scene = Scene::new(test, &[Vec3::splat(20.0), Vec3::new(6.0, 6.0, 30.0)]);
    let [block, peg] = scene.models[..] else {
        unreachable!("two boxes are two models");
    };
    scene.put(peg, block, DVec3::new(0.0, 0.0, 5.0));
    (scene, block, peg)
}

#[test]
fn subtract_then_print_too_leaves_a_block_a_tool_and_a_copy() {
    let (mut scene, block, peg) = pegged("print-too");
    scene.run(
        "shape.subtract",
        &[("model", link(block)), ("with", link(peg))],
    );
    // The peg reaches 20 mm of the block, which is all of its height.
    assert!((scene.volume(block) - (8000.0 - 36.0 * 20.0)).abs() < 1.0);
    let step = scene.last_of(block, scene::BOOLEAN);
    scene.run(
        "shape.print_too",
        &[("model", link(block)), ("step", link(step))],
    );

    let models = scene.all();
    assert_eq!(models.len(), 3);
    let copy = models[2];
    let document = scene.engine.session().editor().document();
    let mut types = StepTypes::new();
    vulcan_ops::register(&mut types);
    assert_eq!(scene::tools(document, &types), [peg].into());
    assert_eq!(copies::set_of(document, peg), [peg, copy]);
    let (own, beside) = (
        scene.engine.world_box(block).unwrap(),
        scene.engine.world_box(copy).unwrap(),
    );
    assert!(
        (beside.min.x - own.max.x - 5.0).abs() < 1e-3,
        "{own:?} {beside:?}"
    );

    let cut = [
        ("model", link(peg)),
        ("at", point(3.0, 3.0, 10.0)),
        ("normal", point(0.0, 0.0, 1.0)),
        ("keep", Value::Choice("this".to_owned())),
    ];
    scene.run("shape.cut", &cut);
    // 10 mm of the peg is left, from the block's bottom to its middle.
    assert!((scene.volume(block) - (8000.0 - 36.0 * 10.0)).abs() < 1.0);
    assert!((scene.volume(copy) - 360.0).abs() < 1.0);
    scene.close();
}

#[test]
fn a_model_cannot_cut_itself_through_another() {
    let (mut scene, block, peg) = pegged("loop");
    let loops = "This link would form a loop.";
    let own = [("model", link(block)), ("with", link(block))];
    assert_eq!(scene.refused("shape.subtract", &own), loops);
    scene.run(
        "shape.subtract",
        &[("model", link(block)), ("with", link(peg))],
    );
    let entries = scene.entries();
    let back = [("model", link(peg)), ("with", link(block))];
    for command in ["shape.join", "shape.intersect", "shape.subtract"] {
        assert_eq!(scene.refused(command, &back), loops);
    }
    let step = scene.last_of(block, scene::BOOLEAN);
    let retool = [
        ("model", link(block)),
        ("step", link(step)),
        ("with", link(block)),
    ];
    assert_eq!(scene.refused("shape.set_tool", &retool), loops);
    assert_eq!(scene.entries(), entries);
    scene.close();
}

#[test]
fn keep_both_then_one_then_both() {
    let mut scene = Scene::new("keep", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    let before = scene.entries();
    let cut = [
        ("model", link(model)),
        ("at", point(10.0, 10.0, 8.0)),
        ("normal", point(0.0, 0.0, 1.0)),
    ];
    scene.run("shape.cut", &cut);
    assert_eq!((scene.all().len(), scene.entries()), (2, before + 1));
    let other = scene.all()[1];
    assert_eq!(
        scene.value(other, "name"),
        Some(Value::Text("box0, other half".to_owned()))
    );
    assert!((scene.volume(model) - 3200.0).abs() < 1.0);
    assert!((scene.volume(other) - 4800.0).abs() < 1.0);

    let step = scene.last_of(model, scene::CUT);
    let keep = |choice: &str| {
        [
            ("model", link(model)),
            ("step", link(step)),
            ("keep", one(Value::Choice(choice.to_owned()))),
        ]
    };
    scene.run("shape.set_cut", &keep("this"));
    assert_eq!((scene.all().len(), scene.entries()), (1, before + 2));
    scene.run("shape.set_cut", &keep("both"));
    assert_eq!((scene.all().len(), scene.entries()), (2, before + 3));
    scene.run("edit.undo", &[]);
    assert_eq!(scene.all().len(), 1);
    scene.run("edit.undo", &[]);
    assert_eq!(scene.all().len(), 2);
    scene.run("edit.undo", &[]);
    assert_eq!(scene.all().len(), 1);
    scene.close();
}

#[test]
fn a_half_lies_on_its_cut() {
    let mut scene = Scene::new("lay", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    let normal = DVec3::new(1.0, 2.0, 3.0).normalize();
    let cut = [
        ("model", link(model)),
        ("at", point(10.0, 10.0, 10.0)),
        ("normal", Value::Point3(normal)),
    ];
    scene.run("shape.cut", &cut);
    let other = scene.all()[1];
    // The cut face of each half looks out of it: along the normal here, against it there.
    for (half, out) in [(model, normal), (other, -normal)] {
        scene.run("shape.lay_on_cut", &[("model", link(half))]);
        let turned = scene.end(half).matrix3.inverse().transpose() * out;
        assert!(
            turned.normalize().abs_diff_eq(DVec3::NEG_Z, 1e-6),
            "{turned}"
        );
        assert!(scene.engine.world_box(half).unwrap().min.z.abs() < 1e-3);
    }
    scene.close();
}

#[test]
fn attach_and_detach_leave_the_model_where_it_was() {
    let mut scene = Scene::new("attach", &[Vec3::splat(6.0), Vec3::splat(20.0)]);
    let [small, large] = scene.models[..] else {
        unreachable!("two boxes are two models");
    };
    let here = Vec3::new(3.0, 3.0, 0.0);
    let there = Vec3::new(20.0, 10.0, 10.0);
    let attach = [
        ("model", link(small)),
        ("here", spot(here, DVec3::NEG_Z)),
        ("to", link(large)),
        ("there", spot(there, DVec3::X)),
    ];
    scene.run("object.attach", &attach);
    let drawn = |scene: &Scene, id, at: Vec3| scene.end(id).transform_point3(at.as_dvec3());
    assert!(drawn(&scene, small, here).abs_diff_eq(drawn(&scene, large, there), 1e-6));
    let set = [
        ("model", link(small)),
        ("turn", one(Value::rad(0.4))),
        ("distance", one(Value::mm(2.0))),
    ];
    scene.run("object.set_attach", &set);
    let apart = drawn(&scene, small, here) - drawn(&scene, large, there);
    assert!((apart.length() - 2.0).abs() < 1e-6, "{apart}");

    let attached = "This model is attached. Change its turn and distance, or detach it.";
    let objects = ("objects", Value::RefList(vec![small]));
    let by = ("by", point(1.0, 0.0, 0.0));
    assert_eq!(
        scene.refused("object.move", &[objects.clone(), by]),
        attached
    );
    let stands = scene.end(small);
    scene.run(
        "object.scale",
        &[objects.clone(), ("x", Value::number(1.0))],
    );
    scene.run("object.drop", std::slice::from_ref(&objects));
    assert!(scene.end(small).abs_diff_eq(stands, 1e-6));

    scene.run("object.detach", &[objects]);
    assert!(scene.end(small).abs_diff_eq(stands, 1e-6));
    assert_eq!(scene.value(small, "attach"), Some(Value::Items(Vec::new())));
    // Deleting the parent detaches as well.
    scene.run("object.attach", &attach);
    let stands = scene.end(small);
    scene.run("object.delete", &[("objects", Value::RefList(vec![large]))]);
    assert!(scene.end(small).abs_diff_eq(stands, 1e-6));
    assert_eq!(scene.value(small, "attach"), Some(Value::Items(Vec::new())));
    scene.close();
}

#[test]
fn arranging_does_not_move_a_hole() {
    let (mut scene, block, peg) = pegged("arrange");
    scene.run(
        "shape.subtract",
        &[("model", link(block)), ("with", link(peg))],
    );
    let volume = scene.volume(block);
    let objects = ("objects", Value::RefList(vec![block, peg]));
    scene.run("object.move", &[objects, ("by", point(60.0, 40.0, 0.0))]);
    let beside = |scene: &Scene| scene.end(block).inverse() * scene.end(peg);
    let (apart, stood) = (beside(&scene), scene.end(block));
    scene.run("plate.arrange", &[]);
    assert!(
        !scene.end(block).abs_diff_eq(stood, 1.0),
        "nothing was arranged"
    );
    assert!(beside(&scene).abs_diff_eq(apart, 1e-6));
    assert!((scene.volume(block) - volume).abs() < 1e-3);
    scene.close();
}

/// A place on the top of a box of 20 mm, `x` across and `y` along it.
fn top(x: f32, y: f32) -> Value {
    spot(Vec3::new(x, y, 20.0), DVec3::Z)
}

fn items(scene: &Scene, step: ObjectId, setting: &str) -> Vec<Item> {
    match scene.value(step, setting) {
        Some(Value::Items(items)) => items,
        other => panic!("{other:?}"),
    }
}

/// How many steps of the kind `kind` the model has.
fn count_of(scene: &Scene, model: ObjectId, kind: &str) -> usize {
    let document = scene.engine.session().editor().document();
    scene::steps_of(document, model)
        .into_iter()
        .filter(|&step| document.object(step).unwrap().kind().to_string() == kind)
        .count()
}

#[test]
fn the_first_hole_makes_its_step_and_the_second_joins_it() {
    let mut scene = Scene::new("holes", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    let before = scene.entries();
    let hole = |at| [("model", link(model)), ("spot", at)];
    scene.run("shape.add_hole", &hole(top(6.0, 6.0)));
    scene.run("shape.add_hole", &hole(top(14.0, 14.0)));

    assert_eq!(count_of(&scene, model, scene::HOLES), 1);
    let holes = items(&scene, scene.last_of(model, scene::HOLES), "holes");
    assert_eq!(holes.len(), 2);
    assert_eq!((holes[0].number, holes[1].number), (1, 2));
    assert_eq!(scene.entries(), before + 2);
    scene.close();
}

#[test]
fn a_plug_makes_one_model_beside_the_part() {
    let mut scene = Scene::new("plugs", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    let hollow = Value::Text("step.hollow".to_owned());
    scene.run("step.add", &[("model", link(model)), ("kind", hollow)]);
    for at in [top(6.0, 6.0), top(14.0, 14.0)] {
        scene.run("shape.add_hole", &[("model", link(model)), ("spot", at)]);
    }
    let step = scene.last_of(model, scene::HOLES);
    let plug = |item, on| {
        [
            ("model", link(model)),
            ("step", link(step)),
            ("item", Value::Int(item)),
            ("on", Value::Bool(on)),
        ]
    };

    scene.run("shape.set_plug", &plug(1, true));
    scene.run("shape.set_plug", &plug(2, true));
    let models = scene.all();
    assert_eq!(models.len(), 2);
    let name = Value::Text("box0, plugs".to_owned());
    assert_eq!(scene.value(models[1], "name"), Some(name));
    let (own, plugs) = (
        scene.engine.world_box(model).unwrap(),
        scene.engine.world_box(models[1]).unwrap(),
    );
    assert!(plugs.min.x >= own.max.x + 5.0, "{own:?} {plugs:?}");

    scene.run("shape.set_plug", &plug(1, false));
    assert_eq!(scene.all().len(), 2);
    scene.run("shape.set_plug", &plug(2, false));
    assert_eq!(scene.all(), [model]);
    scene.close();
}

#[test]
fn painting_a_model_without_a_skin_adds_one() {
    let mut scene = Scene::new("paint", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    let before = scene.entries();
    // One pointer stroke: each run of the drag gives the places passed so far.
    let gesture = GestureId::fresh();
    let command = CommandId::parse("shape.paint").unwrap();
    let mut passed = Vec::new();
    for at in [top(10.0, 10.0), top(12.0, 10.0), top(14.0, 10.0)] {
        passed.push(at);
        let params = [
            (name("model"), link(model)),
            (name("spots"), Value::List(passed.clone())),
        ];
        let params = params.into_iter().collect();
        scene.engine.run(&command, &params, Some(gesture)).unwrap();
        scene.settle();
    }

    assert_eq!(count_of(&scene, model, scene::SKIN), 1);
    let skin = scene.last_of(model, scene::SKIN);
    let painted = Value::Choice("painted".to_owned());
    assert_eq!(scene.value(skin, "where"), Some(painted));
    let paint = items(&scene, skin, "paint");
    assert_eq!(paint.len(), 1);
    assert_eq!(paint[0].values[&name("spots")], Value::List(passed));
    assert_eq!(scene.entries(), before + 1);
    scene.close();
}

/// A step that moves the top of a box of 20 mm up by 0.2 mm.
struct Raise {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Raise {
    fn new() -> Raise {
        Raise {
            schema: KindSchema {
                id: KindId::parse("test.raise").unwrap(),
                label: "Raise".to_owned(),
                params: ParamSchema::new(Vec::new()).unwrap(),
            },
            inputs: [InputDef {
                name: name("input"),
                label: "Input".to_owned(),
                needed: true,
                carries: Carries::Bodies,
                from: InputFrom::Step,
            }],
        }
    }
}

impl StepType for Raise {
    fn schema(&self) -> &KindSchema {
        &self.schema
    }

    fn version(&self) -> u32 {
        1
    }

    fn inputs(&self) -> &[InputDef] {
        &self.inputs
    }

    fn makes(&self) -> Carries {
        Carries::Bodies
    }

    fn work(&self) -> Work<'_> {
        Work::Shape(self)
    }
}

impl ShapeStep for Raise {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Nothing
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let mut bodies = Bodies::clone(call.inputs[0].as_ref().unwrap());
        for body in &mut bodies.bodies {
            let mut corners = body.mesh.vertices.clone();
            for corner in &mut corners {
                if corner.z > 19.9 {
                    corner.z += 0.2;
                }
            }
            body.mesh = Arc::new(Mesh::new(corners, body.mesh.faces.clone()));
        }
        Ok(StepOutput {
            bodies,
            facts: String::new(),
            warnings: Vec::new(),
            places: Vec::new(),
        })
    }
}

/// Registers the kind of [`Raise`].
struct RaiseMod;

impl Mod for RaiseMod {
    fn namespace(&self) -> &str {
        "test"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let mut types = StepTypes::new();
        types.add(Arc::new(Raise::new()));
        let mut catalog = Catalog::default();
        types.add_kinds(&mut catalog).unwrap();
        register_kind(registrar, catalog.kind(&Raise::new().schema.id).unwrap())
    }
}

#[test]
fn a_place_that_moved_can_be_confirmed() {
    let mut scene = Scene::with(
        "confirm",
        &[Vec3::splat(20.0)],
        vec![Box::new(RaiseMod)],
        vec![Arc::new(Raise::new())],
    );
    let model = scene.models[0];
    let hole = [("model", link(model)), ("spot", top(10.0, 10.0))];
    scene.run("shape.add_hole", &hole);
    let step = scene.last_of(model, scene::HOLES);
    let import = scene.last_of(model, scene::IMPORT);
    let raise = [
        ("model", link(model)),
        ("kind", Value::Text("test.raise".to_owned())),
        ("after", link(import)),
    ];
    scene.run("step.add", &raise);
    let state = |scene: &Scene| scene.engine.evaluator().state(model, step).places[0].state;
    let AnchorState::Moved { by_mm } = state(&scene) else {
        panic!("{:?}", state(&scene));
    };
    assert!((by_mm - 0.2).abs() < 1e-4, "{by_mm}");

    let confirm = [
        ("model", link(model)),
        ("step", link(step)),
        ("item", one(Value::Int(1))),
    ];
    scene.run("shape.confirm_place", &confirm);
    assert_eq!(state(&scene), AnchorState::Held);
    scene.close();
}
