// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::{DAffine3, DMat3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::anchor::AnchorState;
use vulcan_graph::scene;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, StepTypes, Work,
};
use vulcan_graph::{
    Bodies, BodyRole, Catalog, GestureId, Item, KindId, KindSchema, ObjectId, ParamSchema,
    ParamValues, Value, built_in_name as name, copies,
};

use crate::fixtures::{Scene, link, spot};
use crate::steps::register_kind;
use crate::{CommandId, Mod, Registrar, RegistryError};

fn point(x: f64, y: f64, z: f64) -> Value {
    Value::Point3(DVec3::new(x, y, z))
}

fn one(value: Value) -> Value {
    Value::List(vec![value])
}

/// What the tests of the shape commands ask of a scene besides.
trait ShapeScene {
    fn refused(&mut self, command: &str, params: &[(&str, Value)]) -> String;
    fn entries(&self) -> usize;
    fn end(&self, model: ObjectId) -> DAffine3;
    fn value(&self, record: ObjectId, setting: &str) -> Option<Value>;
    fn volume(&self, model: ObjectId) -> f64;
    fn put(&mut self, model: ObjectId, other: ObjectId, from: DVec3);
    fn close(self);
}

impl ShapeScene for Scene {
    /// The sentence with which the command is refused.
    fn refused(&mut self, command: &str, params: &[(&str, Value)]) -> String {
        let error = self.start(command, params).unwrap_err();
        let registry = self.engine.session().registry();
        registry.text(&error.message())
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
    let step = scene.step(block, scene::BOOLEAN);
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
    let step = scene.step(block, scene::BOOLEAN);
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

    let step = scene.step(model, scene::CUT);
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
fn a_removed_cut_takes_its_other_half_along() {
    let mut scene = Scene::new("remove", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    for height in [8.0, 4.0] {
        let cut = [
            ("model", link(model)),
            ("at", point(10.0, 10.0, height)),
            ("normal", point(0.0, 0.0, 1.0)),
        ];
        scene.run("shape.cut", &cut);
    }
    let halves = scene.all();
    assert_eq!(halves.len(), 3);
    let last = Value::RefList(vec![scene.step(model, scene::CUT)]);
    let before = scene.entries();
    scene.run("step.remove", &[("steps", last)]);
    assert_eq!(scene.all(), halves[..2]);
    assert_eq!(scene.entries(), before + 1);
    assert!((scene.volume(model) - 3200.0).abs() < 1.0);
    assert!((scene.volume(halves[1]) - 4800.0).abs() < 1.0);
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
    let holes = items(&scene, scene.step(model, scene::HOLES), "holes");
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
    let step = scene.step(model, scene::HOLES);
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
fn the_model_of_the_plugs_follows_the_plugs_whatever_takes_them() {
    let mut scene = Scene::new("plugs-follow", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    let hollow = Value::Text("step.hollow".to_owned());
    scene.run("step.add", &[("model", link(model)), ("kind", hollow)]);
    let hole = [
        ("model", link(model)),
        ("spot", top(6.0, 6.0)),
        ("plug", Value::Bool(true)),
    ];
    scene.run("shape.add_hole", &hole);
    let step = scene.step(model, scene::HOLES);
    assert_eq!(scene.all().len(), 2);
    let text = |text: &str| Value::Text(text.to_owned());
    let holes = |more: &[(&'static str, Value)]| {
        let mut params = vec![("step", link(step)), ("setting", text("holes"))];
        params.extend_from_slice(more);
        params
    };
    let one_item = ("item", Value::Int(1));

    let before = scene.entries();
    scene.run("step.remove_item", &holes(std::slice::from_ref(&one_item)));
    assert_eq!(scene.all(), [model], "removing the hole");
    assert_eq!(scene.entries(), before + 1);
    scene.run("edit.undo", &[]);
    assert_eq!(scene.all().len(), 2);

    for (command, setting) in [("step.set_item", "plug"), ("step.switch_item", "")] {
        let change = |on| {
            let mut params = vec![one_item.clone()];
            if setting.is_empty() {
                params.push(("on", Value::Bool(on)));
            } else {
                params.push(("name", text(setting)));
                params.push(("value", Value::Bool(on)));
            }
            holes(&params)
        };
        scene.run(command, &change(false));
        assert_eq!(scene.all(), [model], "{command} off");
        scene.run(command, &change(true));
        assert_eq!(scene.all().len(), 2, "{command} on");
    }

    scene.run(
        "step.set",
        &[
            ("step", link(step)),
            ("name", text("holes")),
            ("value", Value::Items(Vec::new())),
        ],
    );
    assert_eq!(scene.all(), [model], "setting no holes");
    scene.run("edit.undo", &[]);

    let before = scene.entries();
    scene.run("step.remove", &[("step", link(step))]);
    assert_eq!(scene.all(), [model], "removing the step");
    assert_eq!(scene.entries(), before + 1);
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
    let skin = scene.step(model, scene::SKIN);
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
    let step = scene.step(model, scene::HOLES);
    let import = scene.step(model, scene::IMPORT);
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

#[test]
fn a_plug_made_after_a_scale_has_the_parts_size_and_a_place_of_its_own() {
    let mut scene = Scene::new("late-plug", &[Vec3::splat(20.0), Vec3::splat(20.0)]);
    let [model, wall] = scene.models[..] else {
        unreachable!("two boxes are two models");
    };
    // Where the plugs would go by the width of the part alone.
    scene.put(wall, model, DVec3::new(46.0, 0.0, 0.0));
    let hollow = Value::Text("step.hollow".to_owned());
    scene.run("step.add", &[("model", link(model)), ("kind", hollow)]);
    let hole = [("model", link(model)), ("spot", top(6.0, 6.0))];
    scene.run("shape.add_hole", &hole);
    let factors = ["x", "y", "z"].map(|axis| (axis, Value::number(2.0)));
    let mut scale = vec![("objects", Value::RefList(vec![model]))];
    scale.extend(factors);
    scene.run("object.scale", &scale);
    let step = scene.step(model, scene::HOLES);
    let plug = [
        ("model", link(model)),
        ("step", link(step)),
        ("item", Value::Int(1)),
        ("on", Value::Bool(true)),
    ];
    scene.run("shape.set_plug", &plug);

    let plugs = scene.all()[2];
    let (part, made) = (scene.end(model), scene.end(plugs));
    assert!(made.matrix3.abs_diff_eq(part.matrix3, 1e-9), "{made:?}");
    assert!((made.translation.z - part.translation.z).abs() < 1e-9);
    let drawn = |id| scene.engine.world_box(id).unwrap();
    for other in [model, wall] {
        assert!(
            drawn(plugs).min.x >= drawn(other).max.x + 5.0,
            "{:?} {:?}",
            drawn(plugs),
            drawn(other)
        );
    }
    scene.close();
}

#[test]
fn a_deleted_half_stays_deleted_while_the_plane_moves() {
    let mut scene = Scene::new("deleted-half", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    let cut = [
        ("model", link(model)),
        ("at", point(10.0, 10.0, 8.0)),
        ("normal", point(0.0, 0.0, 1.0)),
    ];
    scene.run("shape.cut", &cut);
    let other = scene.all()[1];
    scene.run("object.delete", &[("objects", Value::RefList(vec![other]))]);

    let step = scene.step(model, scene::CUT);
    let moved = [
        ("model", link(model)),
        ("step", link(step)),
        ("at", one(point(10.0, 10.0, 12.0))),
    ];
    scene.run("shape.set_cut", &moved);
    assert_eq!(scene.all(), [model]);
    scene.close();
}

#[test]
fn laying_a_part_flat_takes_its_tools_along() {
    let (mut scene, block, peg) = pegged("lay-tool");
    scene.run(
        "shape.subtract",
        &[("model", link(block)), ("with", link(peg))],
    );
    let beside = |scene: &Scene| scene.end(block).inverse() * scene.end(peg);
    let (volume, apart, stood) = (scene.volume(block), beside(&scene), scene.end(block));
    let lay = [("object", link(block)), ("direction", point(1.0, 0.0, 0.0))];
    scene.run("object.lay_flat", &lay);
    assert!(
        !scene.end(block).abs_diff_eq(stood, 1.0),
        "nothing was turned"
    );
    assert!(beside(&scene).abs_diff_eq(apart, 1e-6));
    assert!((scene.volume(block) - volume).abs() < 1e-3);
    scene.close();
}

#[test]
fn confirming_a_stroke_with_a_lost_part_paints_nothing_across_the_gap() {
    let mut scene = Scene::new("confirm-stroke", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    // The middle place is 10 mm over the top, where there is no surface.
    let broken = vec![
        top(2.0, 10.0),
        spot(Vec3::new(10.0, 10.0, 30.0), DVec3::Z),
        top(18.0, 10.0),
    ];
    for spots in [broken, vec![top(10.0, 2.0)]] {
        let params = [("model", link(model)), ("spots", Value::List(spots))];
        scene.run("shape.paint", &params);
    }
    let step = scene.step(model, scene::SKIN);
    let before = scene.entries();
    let confirm = [
        ("model", link(model)),
        ("step", link(step)),
        ("item", one(Value::Int(1))),
    ];
    scene.run("shape.confirm_place", &confirm);

    let strokes: Vec<(u32, Value)> = items(&scene, step, "paint")
        .into_iter()
        .map(|item| (item.number, item.values[&name("spots")].clone()))
        .collect();
    let want = [
        (1, one(top(2.0, 10.0))),
        (3, one(top(18.0, 10.0))),
        (2, one(top(10.0, 2.0))),
    ];
    assert_eq!(strokes.len(), 3, "{strokes:?}");
    for ((number, spots), (wanted, at)) in strokes.iter().zip(&want) {
        let (Value::List(spots), Value::List(at)) = (spots, at) else {
            panic!("{spots:?}");
        };
        assert_eq!((number, spots.len()), (wanted, at.len()));
        let (found, at) = (spots[0].as_spot().unwrap(), at[0].as_spot().unwrap());
        assert!(found.at.distance(at.at) < 1e-6, "{found:?}");
    }
    assert_eq!(scene.entries(), before + 1);
    scene.close();
}

#[test]
fn deleted_plugs_stay_deleted_while_the_holes_change() {
    let mut scene = Scene::new("deleted-plugs", &[Vec3::splat(20.0)]);
    let model = scene.models[0];
    let hollow = Value::Text("step.hollow".to_owned());
    scene.run("step.add", &[("model", link(model)), ("kind", hollow)]);
    let hole = |at| {
        [
            ("model", link(model)),
            ("spot", at),
            ("plug", Value::Bool(true)),
        ]
    };
    scene.run("shape.add_hole", &hole(top(6.0, 6.0)));
    let plugs = scene.all()[1];
    scene.run("object.delete", &[("objects", Value::RefList(vec![plugs]))]);

    let step = scene.step(model, scene::HOLES);
    let moved = [
        ("step", link(step)),
        ("setting", Value::Text("holes".to_owned())),
        ("item", Value::Int(1)),
        ("name", Value::Text("spot".to_owned())),
        ("value", top(9.0, 9.0)),
    ];
    scene.run("step.set_item", &moved);
    assert_eq!(scene.all(), [model], "moving the hole");
    scene.run("shape.add_hole", &hole(top(14.0, 14.0)));
    assert_eq!(scene.all(), [model], "adding a plugged hole");
    scene.close();
}

#[test]
fn laying_a_part_flat_takes_a_tool_of_its_group_along() {
    let (mut scene, block, peg) = pegged("lay-grouped-tool");
    let both = [("objects", Value::RefList(vec![block, peg]))];
    scene.run("object.group", &both);
    scene.run(
        "shape.subtract",
        &[("model", link(block)), ("with", link(peg))],
    );
    let beside = |scene: &Scene| scene.end(block).inverse() * scene.end(peg);
    let (apart, stood) = (beside(&scene), scene.end(block));
    let lay = [("object", link(block)), ("direction", point(1.0, 0.0, 0.0))];
    scene.run("object.lay_flat", &lay);
    assert!(
        !scene.end(block).abs_diff_eq(stood, 1.0),
        "nothing was turned"
    );
    assert!(beside(&scene).abs_diff_eq(apart, 1e-6));

    // The part alone, then with the cutter: each time the cutter goes along once.
    for dropped in [vec![block], vec![block, peg]] {
        let lift = [
            ("objects", Value::RefList(vec![block, peg])),
            ("by", point(0.0, 0.0, 30.0)),
        ];
        scene.run("object.move", &lift);
        let lifted = scene.end(block);
        scene.run("object.drop", &[("objects", Value::RefList(dropped))]);
        assert!(
            !scene.end(block).abs_diff_eq(lifted, 1.0),
            "nothing dropped"
        );
        assert!(beside(&scene).abs_diff_eq(apart, 1e-6));
    }
    // The group as one piece.
    let group = scene.value(block, "parent").unwrap();
    let Value::Ref(Some(group)) = group else {
        panic!("{group:?}");
    };
    let objects = ("objects", Value::RefList(vec![group]));
    scene.run(
        "object.move",
        &[objects.clone(), ("by", point(0.0, 0.0, 30.0))],
    );
    scene.run("object.drop", &[objects]);
    assert!(beside(&scene).abs_diff_eq(apart, 1e-6));
    scene.close();
}

/// The volume of the model and the middle of it, in its own coordinates: together they tell
/// where its hole is.
fn solid(scene: &Scene, model: ObjectId) -> (f64, DVec3) {
    let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
    let (mut volume, mut moment) = (0.0, DVec3::ZERO);
    for body in bodies
        .bodies
        .iter()
        .filter(|body| body.role == BodyRole::Part)
    {
        for face in 0..body.mesh.faces.len() {
            let [a, b, c] = body.mesh.corners(face).map(Vec3::as_dvec3);
            let part = a.dot(b.cross(c)) / 6.0;
            volume += part;
            moment += part * (a + b + c) / 4.0;
        }
    }
    (volume, moment / volume)
}

fn same(scene: &Scene, model: ObjectId, was: (f64, DVec3)) {
    let now = solid(scene, model);
    assert!(
        (now.0 - was.0).abs() < 0.1 && now.1.abs_diff_eq(was.1, 1e-3),
        "{was:?} {now:?}"
    );
}

fn nodes(ids: &[ObjectId]) -> (&'static str, Value) {
    ("objects", Value::RefList(ids.to_vec()))
}

/// The block with a hole off its middle, the peg and a linked copy of the block.
fn holed(test: &str) -> (Scene, ObjectId, ObjectId, ObjectId) {
    let (mut scene, block, peg) = pegged(test);
    scene.put(peg, block, DVec3::new(4.0, 3.0, 5.0));
    scene.run(
        "shape.subtract",
        &[("model", link(block)), ("with", link(peg))],
    );
    scene.run("object.copy", &[nodes(&[block])]);
    let copy = scene.all()[2];
    (scene, block, peg, copy)
}

#[test]
fn moving_a_part_or_a_linked_copy_changes_no_hole() {
    let (mut scene, block, peg, copy) = holed("moved");
    let was = solid(&scene, block);
    assert!((was.0 - (8000.0 - 36.0 * 20.0)).abs() < 1.0);
    scene.run(
        "shape.print_too",
        &[
            ("model", link(block)),
            ("step", link(scene.step(block, scene::BOOLEAN))),
        ],
    );
    let printed = scene.all()[3];
    for model in [block, copy] {
        let runs: [(&str, Vec<(&str, Value)>); 3] = [
            ("object.move", vec![("by", point(20.0, 0.0, 7.0))]),
            (
                "object.turn",
                vec![("by", Value::Rotation(DVec3::new(0.3, 0.0, 0.5)))],
            ),
            ("object.lay_flat", vec![("direction", point(1.0, 0.0, 0.0))]),
        ];
        for (command, mut params) in runs {
            params.push(if command == "object.lay_flat" {
                ("object", link(model))
            } else {
                nodes(&[model])
            });
            let (entries, stood) = (scene.entries(), scene.end(model));
            scene.run(command, &params);
            assert!(!scene.end(model).abs_diff_eq(stood, 1e-3), "{command}");
            assert_eq!(scene.entries(), entries + 1, "{command}");
            same(&scene, block, was);
            same(&scene, copy, was);
        }
    }
    // Its place typed into the step moves the part as a drag does, and so does the step off.
    let place = scene.step(block, scene::PLACE);
    let typed = [
        ("step", link(place)),
        ("name", Value::Text("move".to_owned())),
        ("value", point(-15.0, 2.0, 3.0)),
    ];
    let off = [("step", link(place)), ("on", Value::Bool(false))];
    let runs: [(&str, &[(&str, Value)]); 3] = [
        ("step.set", &typed),
        ("step.set_on", &off),
        ("step.remove", &[("step", link(place))]),
    ];
    for (command, params) in runs {
        let stood = scene.end(block);
        scene.run(command, params);
        assert_eq!(
            scene.end(block).abs_diff_eq(stood, 1e-3),
            command == "step.remove",
            "{command}"
        );
        same(&scene, block, was);
        same(&scene, copy, was);
    }
    // The printed copy of the peg shares its height and tilt with the cutter.
    scene.run(
        "object.move",
        &[nodes(&[printed]), ("by", point(0.0, 0.0, 9.0))],
    );
    same(&scene, block, was);
    scene.run("object.drop", &[nodes(&[printed])]);
    same(&scene, block, was);
    // Chosen together they move once.
    let apart = scene.end(block).inverse() * scene.end(peg);
    scene.run(
        "object.move",
        &[nodes(&[block, peg]), ("by", point(5.0, 0.0, 0.0))],
    );
    assert!((scene.end(block).inverse() * scene.end(peg)).abs_diff_eq(apart, 1e-6));
    same(&scene, block, was);
    // The cutter moved alone moves the hole, in both.
    scene.run(
        "object.move",
        &[nodes(&[peg]), ("by", point(0.0, 0.0, 4.0))],
    );
    assert!(!solid(&scene, block).1.abs_diff_eq(was.1, 0.1));
    same(&scene, copy, solid(&scene, block));
    // A scale takes the point the cutter stands at along, and leaves the cutter's size.
    scene.run(
        "object.move",
        &[nodes(&[peg]), ("by", point(0.0, 0.0, -4.0))],
    );
    let middle = |scene: &Scene| {
        let peg = scene.engine.world_box(peg).unwrap().centre();
        scene.end(block).inverse().transform_point3(peg)
    };
    let stood = middle(&scene);
    scene.run(
        "object.scale",
        &[nodes(&[block]), ("x", Value::number(2.0))],
    );
    assert!(middle(&scene).abs_diff_eq(stood, 1e-6));
    assert!((solid(&scene, block).0 - (8000.0 - 36.0 * 20.0 / 2.0)).abs() < 1.0);
    scene.close();
}

#[test]
fn deleting_the_first_model_keeps_the_hole_in_the_others() {
    let (mut scene, block, _, copy) = holed("deleted");
    scene.run(
        "object.move",
        &[nodes(&[copy]), ("by", point(0.0, 50.0, 0.0))],
    );
    let was = solid(&scene, copy);
    let entries = scene.entries();
    scene.run("object.delete", &[nodes(&[block])]);
    same(&scene, copy, was);
    assert_eq!(scene.entries(), entries + 1);
    scene.close();
}

#[test]
fn make_separate_keeps_every_hole_and_gives_the_model_its_own_cutter() {
    for separated in [0, 1] {
        let (mut scene, block, peg, copy) = holed(&format!("separated-{separated}"));
        let was = solid(&scene, block);
        let (alone, rest) = [(block, copy), (copy, block)][separated];
        let entries = scene.entries();
        scene.run("object.separate", &[nodes(&[alone])]);
        assert_eq!(scene.entries(), entries + 1);
        same(&scene, block, was);
        same(&scene, copy, was);
        let models = scene.all();
        assert_eq!(models.len(), 4);
        assert_eq!(scene.engine.tools(), &[peg, models[3]].into());
        // Each goes with its own cutter.
        for model in [alone, rest] {
            scene.run(
                "object.move",
                &[nodes(&[model]), ("by", point(0.0, 40.0, 3.0))],
            );
            same(&scene, block, was);
            same(&scene, copy, was);
        }
        scene.close();
    }
}

#[test]
fn copying_a_part_with_its_cutter_makes_no_second_cutter() {
    for grouped in [true, false] {
        let (mut scene, block, peg, copy) = holed(&format!("with-cutter-{grouped}"));
        scene.run("object.delete", &[nodes(&[copy])]);
        let was = solid(&scene, block);
        let chosen = if grouped {
            scene.run("object.group", &[nodes(&[block, peg])]);
            let Some(Value::Ref(Some(group))) = scene.value(block, "parent") else {
                panic!("not grouped");
            };
            vec![group]
        } else {
            vec![block, peg]
        };
        scene.run("object.copy", &[nodes(&chosen)]);
        let models = scene.all();
        assert_eq!(models.len(), 3, "{grouped}");
        assert_eq!(scene.engine.tools(), &[peg].into());
        same(&scene, models[2], was);
        scene.close();
    }
}

/// The frames of `models` as they are now.
fn ends<const N: usize>(scene: &Scene, models: [ObjectId; N]) -> [DAffine3; N] {
    models.map(|model| scene.end(model))
}

fn assert_frames(after: &[DAffine3], wanted: &[DAffine3], what: &str) {
    for (index, (after, wanted)) in after.iter().zip(wanted).enumerate() {
        assert!(
            after.abs_diff_eq(*wanted, 1e-6),
            "{what}, model {index}: {after} is not {wanted}"
        );
    }
}

fn group_of(scene: &mut Scene, members: &[ObjectId]) -> ObjectId {
    scene.run("object.group", &[nodes(members)]);
    let Some(Value::Ref(Some(group))) = scene.value(members[0], "parent") else {
        panic!("not grouped");
    };
    group
}

fn turn_about_z(scene: &mut Scene, node: ObjectId, angle: f64) {
    let by = Value::Rotation(DVec3::new(0.0, 0.0, angle));
    scene.run("object.turn", &[nodes(&[node]), ("by", by)]);
}

/// The pivot of `group` on the plate.
fn pivot_of(scene: &Scene, group: ObjectId) -> DVec3 {
    let Some(Value::Point3(pivot)) = scene.value(group, "pivot") else {
        panic!("no pivot");
    };
    let frames = scene.engine.evaluator().frames();
    frames.passed(group).transform_point3(pivot)
}

/// `change` about the point `centre`.
fn about(centre: DVec3, change: DAffine3) -> DAffine3 {
    DAffine3::from_translation(centre) * change * DAffine3::from_translation(-centre)
}

/// How high the lowest point of the parts of `model` is, mm, its supports apart.
fn bottom(scene: &Scene, model: ObjectId) -> f64 {
    let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
    let parts = bodies
        .bodies
        .iter()
        .filter(|body| body.role == BodyRole::Part);
    parts
        .flat_map(|body| {
            (0..body.mesh.faces.len())
                .flat_map(|face| body.mesh.corners(face))
                .map(|corner| body.placement.transform_point3(corner.as_dvec3()).z)
        })
        .fold(f64::MAX, f64::min)
}

/// Asserts that the supports of `model`, raft and feet, stand on the plate.
fn assert_stands(scene: &Scene, model: ObjectId, what: &str) {
    let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
    let supports = bodies
        .bodies
        .iter()
        .filter(|body| body.role == BodyRole::Support);
    let lowest = supports
        .flat_map(|body| {
            (0..body.mesh.faces.len())
                .flat_map(|face| body.mesh.corners(face))
                .map(|corner| body.placement.transform_point3(corner.as_dvec3()).z)
        })
        .fold(f64::MAX, f64::min);
    assert!(lowest.abs() < 1e-3, "{what}, {model:?}: {lowest}");
}

fn add_supports(scene: &mut Scene, models: &[ObjectId]) {
    let models = Value::RefList(models.to_vec());
    scene.run("support.add", &[("models", models)]);
}

fn turn_about_x(scene: &mut Scene, node: ObjectId, angle: f64) {
    let by = Value::Rotation(DVec3::new(angle, 0.0, 0.0));
    scene.run("object.turn", &[nodes(&[node]), ("by", by)]);
}

#[test]
fn supports_reach_the_plate_however_the_group_stands() {
    let mut scene = Scene::new("feet", &[Vec3::splat(10.0); 3]);
    let [a, b, child] = scene.models[..] else {
        unreachable!("three boxes are three models");
    };
    scene.put(b, a, DVec3::new(30.0, 40.0, 0.0));
    scene.put(child, a, DVec3::new(-30.0, 20.0, 0.0));
    scene.run("object.set_parent", &[nodes(&[child]), ("parent", link(a))]);
    add_supports(&mut scene, &[a, b, child]);
    let group = group_of(&mut scene, &[a, b]);
    let all = [a, b, child];
    let check = |scene: &Scene, what: &str| {
        for model in all {
            assert_stands(scene, model, what);
        }
    };
    turn_about_x(&mut scene, group, 0.2);
    check(&scene, "tilted");
    turn_about_z(&mut scene, group, 0.9);
    check(&scene, "turned");
    let factors = ["x", "y", "z"].map(|axis| (axis, Value::number(1.5)));
    let [x, y, z] = factors;
    scene.run("object.scale", &[nodes(&[group]), x, y, z]);
    // Scaled about its middle, the group reaches down to where its supports have no room.
    let by = ("by", point(0.0, 0.0, 10.0));
    scene.run("object.move", &[nodes(&[group]), by]);
    check(&scene, "scaled");
    let by = ("by", point(15.0, -25.0, 0.0));
    scene.run("object.move", &[nodes(&[group]), by]);
    check(&scene, "moved");
    // A tilted parent model.
    turn_about_x(&mut scene, a, 0.2);
    check(&scene, "parent tilted");
    scene.close();
}

#[test]
fn a_duplicate_made_in_a_tilted_group_and_supported_stands_on_the_plate() {
    let mut scene = Scene::new("duplicate-feet", &[Vec3::splat(10.0)]);
    let model = scene.models[0];
    let group = group_of(&mut scene, &[model]);
    turn_about_x(&mut scene, group, 0.2);
    scene.run("object.copy", &[nodes(&[model])]);
    let copy = scene.all()[1];
    add_supports(&mut scene, &[model]);
    for model in [model, copy] {
        assert_stands(&scene, model, "supported");
    }
    scene.close();
}

#[test]
fn a_turned_and_scaled_group_moves_its_models_as_one_piece() {
    let mut scene = Scene::new("one-piece", &[Vec3::splat(10.0); 4]);
    let [a, b, c, child] = scene.models[..] else {
        unreachable!("four boxes are four models");
    };
    let tilt = Value::Rotation(DVec3::new(0.3, 0.0, 0.4));
    scene.run("object.turn", &[nodes(&[a]), ("by", tilt)]);
    scene.run("object.scale", &[nodes(&[a]), ("z", Value::number(2.0))]);
    let inner = group_of(&mut scene, &[b, c]);
    let outer = group_of(&mut scene, &[a, inner]);
    scene.run("object.set_parent", &[nodes(&[child]), ("parent", link(a))]);
    let by = ("by", point(5.0, -7.0, 0.0));
    scene.run("object.move", &[nodes(&[outer]), by]);

    let models = [a, b, c, child];
    let before = ends(&scene, models);
    let turn = DAffine3::from_rotation_z(std::f64::consts::FRAC_PI_2);
    let turn = about(pivot_of(&scene, outer), turn);
    turn_about_z(&mut scene, outer, std::f64::consts::FRAC_PI_2);
    assert_frames(&ends(&scene, models), &before.map(|end| turn * end), "turn");

    // A model that hangs on another takes its place and turn, not its size.
    let members = [a, b, c];
    let before = ends(&scene, members);
    let scale = about(
        pivot_of(&scene, outer),
        DAffine3::from_scale(DVec3::splat(1.5)),
    );
    let factors = ["x", "y", "z"].map(|axis| (axis, Value::number(1.5)));
    let [x, y, z] = factors;
    scene.run("object.scale", &[nodes(&[outer]), x, y, z]);
    assert_frames(
        &ends(&scene, members),
        &before.map(|end| scale * end),
        "scale",
    );
    scene.close();
}

#[test]
fn ungroup_and_group_after_a_turn_move_nothing() {
    let mut scene = Scene::new("ungrouped", &[Vec3::splat(10.0); 3]);
    let [linked, frozen, plain] = scene.models[..] else {
        unreachable!("three boxes are three models");
    };
    scene.run("object.copy", &[nodes(&[linked])]);
    let copy = scene.all()[3];
    let kind = ("kind", Value::Text("step.hollow".to_owned()));
    scene.run("step.add", &[("model", link(frozen)), kind]);
    let step = scene.step(frozen, scene::HOLLOW);
    scene.run("step.freeze", &[("step", link(step))]);
    add_supports(&mut scene, &[plain]);
    let all = [linked, copy, frozen, plain];
    let group = group_of(&mut scene, &all);
    turn_about_z(&mut scene, group, 0.8);
    let factors = ["x", "y", "z"].map(|axis| (axis, Value::number(2.0)));
    let [x, y, z] = factors;
    scene.run("object.scale", &[nodes(&[group]), x, y, z]);
    // Room for the supports under the scaled models.
    let by = ("by", point(0.0, 0.0, 10.0));
    scene.run("object.move", &[nodes(&[group]), by]);

    let steps = |scene: &Scene| {
        let document = scene.engine.session().editor().document();
        let frames = scene.engine.evaluator().frames();
        scene::steps_of(document, plain)
            .into_iter()
            .map(|step| frames.before(plain, step))
            .collect::<Vec<_>>()
    };
    let (before, stepped) = (ends(&scene, all), steps(&scene));
    let offset = |scene: &Scene, model| scene.value(model, "offset");
    let none = Some(Value::List(
        DAffine3::IDENTITY
            .to_cols_array()
            .map(Value::number)
            .to_vec(),
    ));
    assert_stands(&scene, plain, "grouped");
    scene.run("object.ungroup", &[nodes(&[group])]);
    assert_frames(&ends(&scene, all), &before, "ungroup");
    assert_stands(&scene, plain, "ungrouped");
    // From the first Place on.
    assert_frames(&steps(&scene)[2..], &stepped[2..], "the steps");
    // The turn and scale go into the steps of the model whose steps are its own and live.
    assert_eq!(offset(&scene, plain), none);
    for model in [linked, copy, frozen] {
        assert_ne!(offset(&scene, model), none);
    }
    group_of(&mut scene, &all);
    assert_frames(&ends(&scene, all), &before, "group");
    assert_stands(&scene, plain, "grouped again");
    scene.close();
}

#[test]
fn a_move_of_a_member_in_a_turned_group_is_the_move_asked_for() {
    let mut scene = Scene::new("member", &[Vec3::splat(10.0); 2]);
    let [a, b] = scene.models[..] else {
        unreachable!("two boxes are two models");
    };
    let group = group_of(&mut scene, &[a, b]);
    turn_about_z(&mut scene, group, std::f64::consts::FRAC_PI_2);
    let before = ends(&scene, [a, b]);
    let by = DVec3::new(10.0, 0.0, 6.0);
    scene.run("object.move", &[nodes(&[a]), ("by", Value::Point3(by))]);
    let moved = DAffine3::from_translation(by) * before[0];
    assert_frames(&ends(&scene, [a, b]), &[moved, before[1]], "move");
    scene.run("object.drop", &[nodes(&[a])]);
    let dropped = DAffine3::from_translation(DVec3::new(10.0, 0.0, 0.0)) * before[0];
    assert_frames(&ends(&scene, [a, b]), &[dropped, before[1]], "drop");
    scene.close();
}

#[test]
fn a_turned_group_keeps_its_hole_and_rests_on_the_plate() {
    let (mut scene, block, peg, copy) = holed("turned-group");
    scene.run("object.delete", &[nodes(&[copy])]);
    let group = group_of(&mut scene, &[block, peg]);
    let was = solid(&scene, block);
    let tilt = Value::Rotation(DVec3::new(0.0, 0.0, 1.0));
    scene.run("object.turn", &[nodes(&[group]), ("by", tilt)]);
    same(&scene, block, was);
    scene.run("object.drop", &[nodes(&[group])]);
    let factors = ["x", "y", "z"].map(|axis| (axis, Value::number(2.0)));
    let [x, y, z] = factors;
    let keep = ("keep_on_plate", Value::Bool(true));
    scene.run("object.scale", &[nodes(&[group]), x, y, z, keep]);
    let lowest = bottom(&scene, block).min(bottom(&scene, peg));
    assert!(lowest.abs() < 1e-3, "{lowest}");
    scene.close();
}

#[test]
fn dropping_a_copy_in_a_tilted_group_moves_no_other_copy() {
    let mut scene = Scene::new("tilted-copy", &[Vec3::splat(10.0)]);
    let upright = scene.models[0];
    add_supports(&mut scene, &[upright]);
    scene.run("object.copy", &[nodes(&[upright])]);
    let tilted = scene.all()[1];
    // The copies stand in groups of different tilt and size.
    let group = group_of(&mut scene, &[tilted]);
    turn_about_x(&mut scene, group, 0.4);
    let factors = ["x", "y", "z"].map(|axis| (axis, Value::number(1.5)));
    let [x, y, z] = factors;
    scene.run("object.scale", &[nodes(&[group]), x, y, z]);
    scene.run("object.drop", &[nodes(&[group])]);

    for (changed, other) in [(tilted, upright), (upright, tilted)] {
        let by = ("by", point(0.0, 0.0, 7.0));
        let stood = ends(&scene, [changed, other]);
        scene.run("object.move", &[nodes(&[changed]), by]);
        let raised = DAffine3::from_translation(DVec3::Z * 7.0) * stood[0];
        assert_frames(
            &ends(&scene, [changed, other]),
            &[raised, stood[1]],
            "raise",
        );
        assert_stands(&scene, changed, "raised");
        scene.run("object.drop", &[nodes(&[changed])]);
        assert_frames(&[scene.end(other)], &[stood[1]], "drop");
        let lift = scene::lift_mm(scene.engine.session().editor().document(), changed);
        assert!((bottom(&scene, changed) - lift).abs() < 1e-3);
        assert_stands(&scene, changed, "dropped");
        let was = scene.end(changed).matrix3;
        turn_about_x(&mut scene, changed, 0.2);
        let turned = DMat3::from_rotation_x(0.2) * was;
        assert!(scene.end(changed).matrix3.abs_diff_eq(turned, 1e-6));
        assert_frames(&[scene.end(other)], &[stood[1]], "turn");
        assert_stands(&scene, changed, "turned");
        assert_stands(&scene, other, "other");
    }
    scene.close();
}
