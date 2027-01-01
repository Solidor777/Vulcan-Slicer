// SPDX-License-Identifier: AGPL-3.0-only
use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DAffine3, DMat3, DVec3, Vec3};
use vulcan_geom::{Box3, Mesh, MeshHash};
use vulcan_graph::eval::ShapeKey;
use vulcan_graph::frames::Frames;
use vulcan_graph::scene::{self, MODEL, PLACE};
use vulcan_graph::step::StepTypes;
use vulcan_graph::{
    Bodies, BodyPart, BodyRole, Catalog, Editor, History, KindId, Message, ObjectId, ParamValues,
    QualifiedName, Supports, Value, copies,
};
use vulcan_io::{MeshStore, write_stl};
use vulcan_task::PoolConfig;

use super::{EditMod, ObjectMod, PlaceFrame, SelectMod, name, placed};
use crate::engine::{Engine, EngineConfig};
use crate::fixtures::{Scene as Boxes, pick_printer};
use crate::{CommandId, JobState, Mod, Registry, Selection, Session, Shapes};

/// Frames worked out from the records, and a 10 mm cube for every model. It counts how often a
/// model's box is read, which takes its mesh.
struct Stand<'a>(Frames, &'a Cell<u32>);

impl Shapes for Stand<'_> {
    fn world_box(&self, model: ObjectId) -> Option<Box3> {
        self.1.set(self.1.get() + 1);
        let middle = self.0.end(model).transform_point3(DVec3::ZERO);
        Some(Box3 {
            min: middle - 5.0,
            max: middle + 5.0,
        })
    }
    fn start_frame(&self, node: ObjectId) -> DAffine3 {
        self.0.start(node)
    }
    fn frame_before(&self, model: ObjectId, step: ObjectId) -> DAffine3 {
        self.0.before(model, step)
    }
    fn end_frame(&self, model: ObjectId) -> DAffine3 {
        self.0.end(model)
    }
    fn passed_frame(&self, node: ObjectId) -> DAffine3 {
        self.0.passed(node)
    }
    fn kept(&self, _model: ObjectId, _step: ObjectId) -> Result<ParamValues, Message> {
        unimplemented!("no command here keeps a result")
    }
    fn shape_key(&self, _model: ObjectId) -> Option<ShapeKey> {
        None
    }
    fn bodies(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Arc<Bodies>, Message> {
        unimplemented!("no command here reads bodies")
    }
    fn parts(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Vec<BodyPart>, Message> {
        unimplemented!("no command here reads parts")
    }
    fn supports(
        &self,
        _model: ObjectId,
        _step: Option<ObjectId>,
    ) -> Result<Option<Supports>, Message> {
        unimplemented!("no command here reads supports")
    }
    fn tools(&self) -> BTreeSet<ObjectId> {
        unimplemented!("no command here reads tools")
    }
}

struct Project {
    session: Session,
    types: StepTypes,
    models: [ObjectId; 2],
    boxes_read: Cell<u32>,
}

impl Project {
    /// Two imported models on one plate, apart from each other.
    fn new() -> Project {
        Project::supported(&[])
    }

    /// The same, with a Supports step on each model that `with` names by its place among the two.
    fn supported(with: &[usize]) -> Project {
        let mut types = StepTypes::default();
        vulcan_ops::register(&mut types);
        let mut catalog = Catalog::default();
        scene::add_scene_kinds(&mut catalog).unwrap();
        types.add_kinds(&mut catalog).unwrap();
        let document = scene::new_document(&catalog);
        let plate = document.objects().next().unwrap().id();
        let catalog = Arc::new(catalog);
        let mut editor = Editor::from_parts(document, History::default(), catalog);
        let label = Message::new(QualifiedName::parse("test.setup").unwrap());
        let models = [DVec3::new(20.0, 30.0, 0.0), DVec3::new(90.0, 40.0, 0.0)].map(|at| {
            editor
                .edit(&label, None, |edit| {
                    let step = edit.insert(
                        &KindId::parse(scene::IMPORT).unwrap(),
                        ParamValues::from([
                            (name("file_name"), Value::Text("cube.stl".to_owned())),
                            (name("mesh"), Value::Mesh(MeshHash::from_bytes([0; 32]))),
                            (name("reference_point"), Value::Point3(DVec3::ZERO)),
                        ]),
                    )?;
                    let offset = DAffine3::from_translation(at).to_cols_array();
                    edit.insert(
                        &KindId::parse(MODEL).unwrap(),
                        ParamValues::from([
                            (name("plate"), Value::Ref(Some(plate))),
                            (name("last"), Value::Ref(Some(step))),
                            (
                                name("offset"),
                                Value::List(offset.map(Value::number).to_vec()),
                            ),
                        ]),
                    )
                })
                .unwrap()
        });
        for &index in with {
            let model = models[index];
            editor
                .edit(&label, None, |edit| {
                    copies::add_supports(edit, model, ParamValues::new())
                })
                .unwrap();
        }
        editor.clear_history();
        let mods: [&dyn Mod; 3] = [&ObjectMod, &EditMod, &SelectMod];
        let mut session = Session::new(Arc::new(Registry::from_mods(mods).unwrap()));
        session.set_project(editor, None, Default::default(), Vec::new());
        Project {
            session,
            types,
            models,
            boxes_read: Cell::new(0),
        }
    }

    fn frames(&self) -> Frames {
        Frames::of(self.session.editor().document(), &self.types)
    }

    fn run(&mut self, command: &str, params: &[(&str, Value)]) {
        let params = params
            .iter()
            .map(|(id, value)| (name(id), value.clone()))
            .collect();
        let shapes = Stand(self.frames(), &self.boxes_read);
        let meshes = Arc::new(MeshStore::new(PathBuf::from("unused")));
        let command = CommandId::parse(command).unwrap();
        self.session
            .run(&command, &params, None, &shapes, &meshes)
            .unwrap();
    }

    fn entries(&self) -> usize {
        self.session.editor().history().entries().count()
    }
}

#[test]
fn five_drags_change_one_place_and_make_five_entries() {
    let mut project = Project::new();
    let model = project.models[0];
    project.session.set_selection(Selection::from_ids([model]));
    let start = project.frames().end(model).translation;

    for _ in 0..5 {
        project.run(
            "object.move",
            &[("by", Value::Point3(DVec3::new(1.0, 2.0, 0.0)))],
        );
    }

    let document = project.session.editor().document();
    let places = document
        .objects()
        .filter(|object| object.kind().name().to_string() == PLACE)
        .count();
    assert_eq!(places, 1);
    assert_eq!(project.entries(), 5);
    let moved = project.frames().end(model).translation - start;
    assert!(moved.abs_diff_eq(DVec3::new(5.0, 10.0, 0.0), 1e-9));
}

#[test]
fn a_tilt_a_scale_and_a_height_go_before_the_supports() {
    let mut project = Project::supported(&[0]);
    let model = project.models[0];
    project.session.set_selection(Selection::from_ids([model]));
    let chain = |project: &Project| {
        let document = project.session.editor().document();
        scene::steps_of(document, model)
    };
    let value = |project: &Project, step: ObjectId, setting: &str| {
        let document = project.session.editor().document();
        document
            .object(step)
            .unwrap()
            .value(&name(setting))
            .cloned()
    };
    let [import, supports, own] = chain(&project)[..] else {
        panic!("{:?}", chain(&project));
    };

    // No Place stands before the Supports step, so one is put there.
    let tilt = DVec3::new(0.3, 0.0, 0.0);
    project.run("object.turn", &[("by", Value::Rotation(tilt))]);
    let [_, place, ..] = chain(&project)[..] else {
        panic!("{:?}", chain(&project));
    };
    assert_eq!(chain(&project), [import, place, supports, own]);

    // With the Supports step shown, that Place takes the scale and the height, and the own Place
    // the position.
    project.session.show_step(model, Some(supports));
    project.run("object.scale", &[("z", Value::number(2.0))]);
    let by = DVec3::new(4.0, 0.0, 6.0);
    project.run("object.move", &[("by", Value::Point3(by))]);
    assert_eq!(chain(&project), [import, place, supports, own]);
    for (step, setting, want) in [
        (place, "scale_z", Value::number(2.0)),
        (place, "turn", Value::Rotation(tilt)),
    ] {
        assert_eq!(value(&project, step, setting), Some(want), "{setting}");
    }
    let height = Value::Point3(DVec3::new(0.0, 0.0, 6.0));
    assert_eq!(value(&project, place, "move"), Some(height));
    let at = Value::Point3(DVec3::new(4.0, 0.0, 0.0));
    assert_eq!(value(&project, own, "move"), Some(at));
}

#[test]
fn a_turn_past_90_degrees_about_y_keeps_its_angles() {
    let mut project = Project::new();
    let model = project.models[0];
    project.session.set_selection(Selection::from_ids([model]));
    let stored = |project: &Project| {
        let document = project.session.editor().document();
        let place = *scene::steps_of(document, model).last().unwrap();
        match document.object(place).unwrap().value(&name("turn")) {
            Some(Value::Rotation(turn)) => *turn,
            other => panic!("{other:?}"),
        }
    };
    for (step, total) in [(85.0_f64, 85.0_f64), (15.0, 100.0)] {
        let by = DVec3::new(0.0, step.to_radians(), 0.0);
        project.run("object.turn", &[("by", Value::Rotation(by))]);
        let want = DVec3::new(0.0, total.to_radians(), 0.0);
        let got = stored(&project);
        assert!(got.abs_diff_eq(want, 1e-9), "{got}");
    }
}

#[test]
fn delete_with_a_step_selected_removes_the_step_and_keeps_the_model() {
    let mut project = Project::new();
    let model = project.models[0];
    project.session.set_selection(Selection::from_ids([model]));
    project.run("object.move", &[("by", Value::Point3(DVec3::X))]);
    let steps = scene::steps_of(project.session.editor().document(), model);
    let place = *steps.last().unwrap();
    let chosen = [
        ("objects", Value::RefList(vec![model])),
        ("step", Value::Ref(Some(place))),
    ];
    project.run("select.set", &chosen);

    project.run("object.delete", &[]);

    let document = project.session.editor().document();
    assert!(document.object(place).is_none());
    assert!(document.object(model).is_some());
}

#[test]
fn a_move_of_several_models_reads_no_mesh() {
    let mut project = Project::new();
    project
        .session
        .set_selection(Selection::from_ids(project.models));
    let by = DVec3::new(1.0, 2.0, 0.0);
    project.run("object.move", &[("by", Value::Point3(by))]);
    assert_eq!(project.boxes_read.get(), 0);
}

#[test]
fn a_hidden_model_does_not_move_the_centre_of_a_turn() {
    let mut project = Project::new();
    let [seen, hidden] = project.models;
    let ids = Value::RefList(vec![hidden]);
    let off = ("visible", Value::Bool(false));
    project.run("object.set_visible", &[("objects", ids), off]);
    project
        .session
        .set_selection(Selection::from_ids(project.models));
    let before = project.frames().end(seen).translation;

    let by = Value::Rotation(DVec3::new(0.0, 0.0, 1.0));
    project.run("object.turn", &[("by", by)]);

    let after = project.frames().end(seen).translation;
    assert!(after.abs_diff_eq(before, 1e-9), "{after} is not {before}");
}

#[test]
fn grouping_and_ungrouping_move_nothing() {
    let mut project = Project::new();
    let models = project.models;
    project.session.set_selection(Selection::from_ids(models));
    // A turn gives each model a Place, so there is more than the offset to keep.
    project.run(
        "object.turn",
        &[("by", Value::Rotation(DVec3::new(0.2, 0.4, 0.6)))],
    );
    let frames = |project: &Project| models.map(|model| project.frames().end(model));
    let before = frames(&project);
    let still = |after: [DAffine3; 2]| {
        for (after, before) in after.iter().zip(before) {
            assert!(after.abs_diff_eq(before, 1e-9), "{after} is not {before}");
        }
    };

    project.run("object.group", &[]);
    still(frames(&project));
    project.run("object.ungroup", &[]);
    still(frames(&project));
    assert_eq!(project.session.selection().ids(), models);
}

#[test]
fn typing_a_group_position_moves_its_models() {
    let mut project = Project::new();
    let models = project.models;
    project.session.set_selection(Selection::from_ids(models));
    project.run("object.group", &[]);
    let group = project.session.selection().ids()[0];
    let ends = |project: &Project| models.map(|model| project.frames().end(model).translation);
    let before = ends(&project);
    let count = project.entries();

    let by = DVec3::new(3.0, -4.0, 0.0);
    project.run(
        "object.set",
        &[
            ("objects", Value::RefList(vec![group])),
            ("name", Value::Text("move".to_owned())),
            ("value", Value::Point3(by)),
        ],
    );

    for (after, before) in ends(&project).into_iter().zip(before) {
        assert!(after.abs_diff_eq(before + by, 1e-9));
    }
    assert_eq!(project.entries(), count + 1);
}

/// A folder that goes to the recycle bin when it is dropped.
struct Folder(PathBuf);

/// An engine that holds imported wedges. The fields drop in this order, so the engine has let go
/// of the folder when it is recycled.
struct Scene {
    engine: Engine,
    _folder: Folder,
}

/// The unit normal of the sloped face of the wedge, not scaled to length.
const SLOPE: DVec3 = DVec3::new(1.0, 0.0, 2.0);

impl Scene {
    fn new(test: &str, models: usize) -> Scene {
        let name = format!("vulcan-objects-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        // A prism over a right triangle, 20 mm along X, 10 mm along Y and Z.
        let corners = [0.0, 10.0]
            .into_iter()
            .flat_map(|y| [(0.0, 0.0), (20.0, 0.0), (0.0, 10.0)].map(|(x, z)| Vec3::new(x, y, z)))
            .collect();
        let faces = vec![
            [0, 1, 2],
            [3, 5, 4],
            [0, 3, 4],
            [0, 4, 1],
            [0, 2, 5],
            [0, 5, 3],
            [1, 4, 5],
            [1, 5, 2],
        ];
        let paths: Vec<Value> = (0..models)
            .map(|index| {
                let path = folder.join(format!("wedge{index}.stl"));
                let mesh = Mesh::new(Vec::clone(&corners), faces.clone());
                write_stl(&path, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
                Value::Path(path)
            })
            .collect();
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
        let mut scene = Scene {
            engine,
            _folder: Folder(folder),
        };
        scene.run("file.import", &[("paths", Value::List(paths))]);
        scene
    }

    /// Closes the engine, which waits for what it still writes into the folder.
    fn close(self) {
        self.engine.close().unwrap();
    }

    /// Runs a command and pumps until its job and all steps have ended.
    fn run(&mut self, command: &str, params: &[(&str, Value)]) {
        self.start(command, params);
        self.settle();
    }

    fn start(&mut self, command: &str, params: &[(&str, Value)]) {
        let params = params
            .iter()
            .map(|(id, value)| (name(id), value.clone()))
            .collect();
        let command = CommandId::parse(command).unwrap();
        self.engine.run(&command, &params, None).unwrap();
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

    fn models(&self) -> Vec<ObjectId> {
        let kind = KindId::parse(MODEL).unwrap();
        let document = self.engine.session().editor().document();
        document
            .objects_of_kind(&kind)
            .map(|model| model.id())
            .collect()
    }

    fn end(&self, model: ObjectId) -> DAffine3 {
        self.engine.evaluator().frames().end(model)
    }

    fn entries(&self) -> usize {
        self.engine.session().editor().history().undo_len()
    }

    fn move_by(&mut self, node: ObjectId, by: DVec3) {
        let objects = ("objects", Value::RefList(vec![node]));
        self.run("object.move", &[objects, ("by", Value::Point3(by))]);
    }

    fn turn_by(&mut self, node: ObjectId, by: DVec3) {
        let objects = ("objects", Value::RefList(vec![node]));
        self.run("object.turn", &[objects, ("by", Value::Rotation(by))]);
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

#[test]
fn a_tilted_wedge_laid_flat_rests_at_0() {
    let mut scene = Scene::new("lay", 1);
    let model = scene.models()[0];
    scene.turn_by(model, DVec3::new(0.3, 0.5, 0.2));

    let object = ("object", Value::Ref(Some(model)));
    scene.run(
        "object.lay_flat",
        &[object, ("direction", Value::Point3(SLOPE))],
    );

    let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
    let lowest = bodies
        .bodies
        .iter()
        .filter_map(|body| vulcan_geom::placed_bounds(&body.mesh, &body.placement))
        .map(|bounds| bounds.min.z)
        .fold(f64::MAX, f64::min);
    assert!(lowest.abs() < 1e-4, "{lowest}");
    let linear = scene.end(model).matrix3;
    let normal = (linear.inverse().transpose() * SLOPE).normalize();
    assert!(normal.abs_diff_eq(DVec3::NEG_Z, 1e-6), "{normal}");
    scene.close();
}

#[test]
fn a_supported_wedge_laid_flat_rests_at_the_lift() {
    let mut scene = Scene::new("lay-supported", 1);
    let model = scene.models()[0];
    let target = ("model", Value::Ref(Some(model)));
    let kind = Value::Text(scene::SUPPORTS.to_owned());
    scene.run("step.add", &[target, ("kind", kind)]);
    scene.turn_by(model, DVec3::new(0.3, 0.5, 0.2));

    let object = ("object", Value::Ref(Some(model)));
    scene.run(
        "object.lay_flat",
        &[object, ("direction", Value::Point3(SLOPE))],
    );

    let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
    let lift = bodies.supports.as_ref().unwrap().set.base.lift_mm;
    let lowest = bodies
        .bodies
        .iter()
        .filter(|body| body.role == BodyRole::Part)
        .filter_map(|body| vulcan_geom::placed_bounds(&body.mesh, &body.placement))
        .map(|bounds| bounds.min.z)
        .fold(f64::MAX, f64::min);
    assert!((lowest - f64::from(lift)).abs() < 1e-4, "{lowest} {lift}");

    // Raised by hand and dropped, it stands on its supports again as it did.
    let rested = scene.end(model).translation;
    scene.move_by(model, DVec3::new(0.0, 0.0, 6.0));
    scene.run("object.drop", &[("objects", Value::RefList(vec![model]))]);
    let dropped = scene.end(model).translation;
    assert!(dropped.abs_diff_eq(rested, 1e-4), "{dropped} {rested}");
    scene.close();
}

#[test]
fn a_supported_model_turns_and_scales_about_the_point_given() {
    let mut scene = Scene::new("turn-supported", 1);
    let model = scene.models()[0];
    let target = ("model", Value::Ref(Some(model)));
    let kind = Value::Text(scene::SUPPORTS.to_owned());
    scene.run("step.add", &[target, ("kind", kind)]);
    let middle = |scene: &Scene| {
        let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
        let part = bodies
            .bodies
            .iter()
            .find(|body| body.role == BodyRole::Part);
        let part = part.unwrap();
        vulcan_geom::placed_bounds(&part.mesh, &part.placement)
            .unwrap()
            .centre()
    };
    let before = middle(&scene);
    let centre = Value::List(before.to_array().map(Value::mm).to_vec());
    let objects = ("objects", Value::RefList(vec![model]));
    let by = Value::Rotation(DVec3::new(std::f64::consts::PI, 0.0, 0.0));

    scene.run(
        "object.turn",
        &[objects.clone(), ("by", by), ("centre", centre.clone())],
    );
    let turned = middle(&scene);
    assert!(turned.abs_diff_eq(before, 1e-4), "{turned} {before}");

    let twice = |axis| (axis, Value::number(2.0));
    let factors = ["x", "y", "z"].map(twice);
    scene.run(
        "object.scale",
        &[&[objects, ("centre", centre)], &factors[..]].concat(),
    );
    let scaled = middle(&scene);
    assert!(scaled.abs_diff_eq(before, 1e-4), "{scaled} {before}");
    scene.close();
}

#[test]
fn a_model_shown_before_its_supports_keeps_the_handles_on_it() {
    let mut scene = Scene::new("handles", 1);
    let first = scene.models()[0];
    let target = ("model", Value::Ref(Some(first)));
    let kind = Value::Text(scene::SUPPORTS.to_owned());
    scene.run("step.add", &[target, ("kind", kind)]);
    scene.move_by(first, DVec3::new(0.0, 0.0, 4.0));
    scene.run("object.copy", &[("objects", Value::RefList(vec![first]))]);
    let model = scene.models()[1];
    // Under a tilted group the copy's own Place raises it above the step shown.
    scene.run("object.group", &[("objects", Value::RefList(vec![model]))]);
    let kind = KindId::parse(scene::GROUP).unwrap();
    let document = scene.engine.session().editor().document();
    let group = document.objects_of_kind(&kind).next().unwrap().id();
    scene.turn_by(group, DVec3::new(0.2, 0.0, 0.0));
    let document = scene.engine.session().editor().document();
    let place = scene::steps_of(document, model)[1];
    let target = ("model", Value::Ref(Some(model)));
    scene.run("step.show", &[target, ("step", Value::Ref(Some(place)))]);

    let shown = |scene: &Scene| {
        let bodies = scene.engine.evaluator().bodies(model, Some(place));
        bodies.unwrap().frame
    };
    let frames = scene.engine.evaluator().frames();
    let handles = placed(scene.engine.session(), model, |frame| match frame {
        PlaceFrame::Start(node) => frames.start(node),
        PlaceFrame::Before(model, step) => frames.before(model, step),
        PlaceFrame::End(model) => frames.end(model),
        PlaceFrame::Passed(node) => frames.passed(node),
    });
    let before = shown(&scene);
    // They stand on the pivot of the model as drawn, at its height, and turn about the plate's
    // axes.
    let centre = handles.carried.transform_point3(handles.at + handles.moved);
    let pivot = before.transform_point3(handles.pivot);
    assert!(centre.abs_diff_eq(pivot, 1e-9), "{centre} {pivot}");

    // A turn about an axis across the group's tilt, which the copy takes on its own.
    let ended = scene.end(model).matrix3;
    scene.turn_by(model, DVec3::new(0.0, 0.3, 0.0));
    let turned = scene.end(model).matrix3;
    let wanted = DMat3::from_rotation_y(0.3) * ended;
    assert!(turned.abs_diff_eq(wanted, 1e-9), "{turned} {wanted}");
    scene.close();
}

#[test]
fn a_tilt_after_copying_reaches_every_copy() {
    let mut scene = Scene::new("copies", 1);
    let first = scene.models()[0];
    let objects = ("objects", Value::RefList(vec![first]));
    scene.run("object.copy", &[objects, ("count", Value::Int(2))]);
    let models = scene.models();
    assert_eq!(models.len(), 3);
    let before: Vec<DAffine3> = models.iter().map(|&model| scene.end(model)).collect();

    scene.move_by(models[1], DVec3::new(0.0, 7.0, 0.0));
    scene.turn_by(models[1], DVec3::new(0.0, 0.0, 0.4));
    for index in [0, 2] {
        assert!(scene.end(models[index]).abs_diff_eq(before[index], 1e-9));
    }
    assert!(!scene.end(models[1]).abs_diff_eq(before[1], 1e-3));

    scene.turn_by(models[1], DVec3::new(0.3, 0.0, 0.0));

    // The height of the up axis shows the tilt, whatever each copy's turn about the vertical.
    let tilt = |model| scene.end(model).matrix3.z_axis.z;
    for &model in &models {
        assert!(
            (tilt(model) - 0.3_f64.cos()).abs() < 1e-9,
            "{}",
            tilt(model)
        );
    }
    scene.close();
}

#[test]
fn arranging_keeps_the_layout_of_a_group() {
    let mut scene = Scene::new("group", 3);
    let [a, b, _] = scene.models()[..] else {
        panic!("three models")
    };
    scene.run("object.group", &[("objects", Value::RefList(vec![a, b]))]);
    let group = scene.engine.session().selection().ids()[0];
    scene.move_by(group, DVec3::new(-80.0, -60.0, 0.0));
    let layout = |scene: &Scene| scene.end(a).inverse() * scene.end(b);
    let (before, at) = (layout(&scene), scene.end(a));

    scene.run("plate.arrange", &[]);

    assert!(!scene.end(a).abs_diff_eq(at, 1.0), "nothing was arranged");
    assert!(layout(&scene).abs_diff_eq(before, 1e-9));
    scene.close();
}

#[test]
fn a_change_while_arranging_moves_nothing() {
    let mut scene = Scene::new("changed", 2);
    let [a, b] = scene.models()[..] else {
        panic!("two models")
    };
    scene.move_by(a, DVec3::new(-80.0, -60.0, 0.0));

    // The arrangement is applied only by the next pump.
    scene.start("plate.arrange", &[]);
    let objects = ("objects", Value::RefList(vec![b]));
    scene.start(
        "object.move",
        &[objects, ("by", Value::Point3(DVec3::new(0.0, 5.0, 0.0)))],
    );
    let (frames, entries) = ([scene.end(a), scene.end(b)], scene.entries());
    scene.settle();

    assert_eq!([scene.end(a), scene.end(b)], frames);
    assert_eq!(scene.entries(), entries);
    let problems = scene.engine.problems();
    let registry = scene.engine.session().registry();
    let texts: Vec<String> = problems
        .iter()
        .map(|problem| registry.text(&problem.text))
        .collect();
    assert_eq!(
        texts,
        ["A model changed while arranging, so nothing was moved."]
    );
    scene.close();
}

/// The boxes of the models on the plate, seen from above.
fn footprints(scene: &Scene) -> Vec<Box3> {
    scene
        .models()
        .into_iter()
        .map(|model| {
            let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
            bodies
                .bodies
                .iter()
                .filter_map(|body| vulcan_geom::placed_bounds(&body.mesh, &body.placement))
                .reduce(Box3::union)
                .unwrap()
        })
        .collect()
}

#[test]
fn copying_twice_keeps_every_model_clear() {
    let mut scene = Scene::new("copy-twice", 2);
    let objects = ("objects", Value::RefList(vec![scene.models()[0]]));
    scene.run("object.copy", std::slice::from_ref(&objects));
    scene.run("object.copy", &[objects]);

    let boxes = footprints(&scene);
    assert_eq!(boxes.len(), 4);
    for (index, a) in boxes.iter().enumerate() {
        for b in &boxes[index + 1..] {
            let apart =
                a.max.x < b.min.x || b.max.x < a.min.x || a.max.y < b.min.y || b.max.y < a.min.y;
            assert!(apart, "{a:?} meets {b:?}");
        }
    }
    scene.close();
}

#[test]
fn a_copy_takes_the_attached_parts_along() {
    let mut scene = Scene::new("copy-attached", 2);
    let [host, part] = scene.models()[..] else {
        panic!("two models")
    };
    let objects = ("objects", Value::RefList(vec![part]));
    scene.run(
        "object.set_parent",
        &[objects, ("parent", Value::Ref(Some(host)))],
    );

    scene.run("object.copy", &[("objects", Value::RefList(vec![host]))]);

    let models = scene.models();
    assert_eq!(models.len(), 4);
    let relative = |a, b| scene.end(a).inverse() * scene.end(b);
    let held = relative(host, part);
    assert!(relative(models[2], models[3]).abs_diff_eq(held, 1e-9));
    let document = scene.engine.session().editor().document();
    let parent = document.object(models[3]).unwrap().value(&name("parent"));
    assert_eq!(parent, Some(&Value::Ref(Some(models[2]))));
    scene.close();
}

#[test]
fn a_copy_keeps_the_exposure_of_its_model() {
    let mut scene = Scene::new("copy-exposure", 2);
    let model = scene.models()[0];
    let time = Value::Number {
        value: 4.0,
        unit: vulcan_graph::Unit::Second,
    };
    scene.run(
        "object.set",
        &[
            ("objects", Value::RefList(vec![model])),
            ("name", Value::Text("exposure".to_owned())),
            ("value", time.clone()),
        ],
    );

    scene.run("object.copy", &[("objects", Value::RefList(vec![model]))]);

    let copy = scene.models()[2];
    let document = scene.engine.session().editor().document();
    let held = document.object(copy).unwrap().value(&name("exposure"));
    assert_eq!(held, Some(&time));
    scene.close();
}

#[test]
fn the_copy_of_an_attached_model_stands_free_beside_it() {
    let mut scene = Scene::new("copy-free", 2);
    let [host, part] = scene.models()[..] else {
        panic!("two models")
    };
    let place = |at: DVec3, facing: DVec3| Value::Spot {
        at,
        facing,
        origin: 0,
    };
    scene.run(
        "object.attach",
        &[
            ("model", Value::Ref(Some(part))),
            ("here", place(DVec3::new(10.0, 5.0, 0.0), DVec3::NEG_Z)),
            ("to", Value::Ref(Some(host))),
            ("there", place(DVec3::new(0.0, 5.0, 3.0), DVec3::NEG_X)),
        ],
    );
    let stands = scene.end(part);

    scene.run("object.copy", &[("objects", Value::RefList(vec![part]))]);

    let copy = scene.models()[2];
    let document = scene.engine.session().editor().document();
    let value = |id| document.object(copy).unwrap().value(&name(id)).cloned();
    assert_eq!(value("attach"), Some(Value::Items(Vec::new())));
    assert_eq!(value("parent"), Some(Value::Ref(None)));
    let made = scene.end(copy);
    assert!(made.matrix3.abs_diff_eq(stands.matrix3, 1e-9), "{made:?}");
    let [own, beside] = [part, copy].map(|model| scene.engine.world_box(model).unwrap());
    let apart = own.max.x < beside.min.x
        || beside.max.x < own.min.x
        || own.max.y < beside.min.y
        || beside.max.y < own.min.y;
    assert!(apart, "{own:?} {beside:?}");
    scene.close();
}

#[test]
fn arranging_leaves_a_hidden_model_where_it_is() {
    let mut scene = Scene::new("hidden", 2);
    let [seen, hidden] = scene.models()[..] else {
        panic!("two models")
    };
    scene.move_by(hidden, DVec3::new(-80.0, -60.0, 0.0));
    let objects = ("objects", Value::RefList(vec![hidden]));
    scene.run(
        "object.set_visible",
        &[objects, ("visible", Value::Bool(false))],
    );
    let before = scene.end(hidden);
    scene.move_by(seen, DVec3::new(-80.0, -60.0, 0.0));

    scene.run("plate.arrange", &[]);

    assert_eq!(scene.end(hidden), before);
    scene.close();
}

/// The lowest point of `model` and the height of the middle of its box.
fn heights(scene: &Boxes, model: ObjectId) -> (f64, f64) {
    let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
    let bounds = bodies
        .bodies
        .iter()
        .filter_map(|body| vulcan_geom::placed_bounds(&body.mesh, &body.placement))
        .reduce(Box3::union)
        .unwrap();
    (bounds.min.z, bounds.centre().z)
}

/// Turns the first model a quarter about X and keeps it on the plate.
fn turn_on_plate(scene: &mut Boxes) {
    let by = Value::Rotation(DVec3::new(std::f64::consts::FRAC_PI_2, 0.0, 0.0));
    let objects = ("objects", Value::RefList(vec![scene.models[0]]));
    scene.run(
        "object.turn",
        &[objects, ("by", by), ("keep_on_plate", Value::Bool(true))],
    );
}

#[test]
fn a_turned_model_stands_on_the_plate_again() {
    let mut scene = Boxes::new("keep-turned", &[Vec3::new(10.0, 10.0, 40.0)]);
    turn_on_plate(&mut scene);
    let (lowest, _) = heights(&scene, scene.models[0]);
    assert!(lowest.abs() < 1e-6, "{lowest}");
}

#[test]
fn a_raised_model_stays_raised_when_turned() {
    let mut scene = Boxes::new("keep-raised", &[Vec3::new(10.0, 10.0, 40.0)]);
    let model = scene.models[0];
    let objects = ("objects", Value::RefList(vec![model]));
    let by = Value::Point3(DVec3::new(0.0, 0.0, 5.0));
    scene.run("object.move", &[objects, ("by", by)]);
    let (_, middle) = heights(&scene, model);
    turn_on_plate(&mut scene);
    let (_, after) = heights(&scene, model);
    assert!((after - middle).abs() < 1e-6, "{middle} {after}");
}

/// Gives the plate of `scene` a printer whose plate is 100 by 100 mm.
fn use_small_plate(scene: &mut Boxes) {
    let text = |text: &str| Value::Text(text.to_owned());
    let kind = ("kind", Value::Choice("machine".to_owned()));
    let from = ("from", text("Elegoo Saturn"));
    scene.run(
        "profile.new",
        &[kind.clone(), ("name", text("Small")), from],
    );
    let values = ("values", text(r#"{"size": [100, 100, 150]}"#));
    scene.run("profile.set", &[kind, ("name", text("Small")), values]);
    let plate = crate::plate::first_plate(scene.engine.session().editor().document());
    let plate = ("plate", Value::Ref(Some(plate)));
    scene.run("plate.set_machine", &[plate, ("name", text("Small"))]);
}

#[test]
fn filling_keeps_every_copy_on_the_plate() {
    let mut scene = Boxes::new("fill", &[Vec3::splat(40.0)]);
    use_small_plate(&mut scene);
    let model = scene.models[0];
    let corner = -scene.engine.world_box(model).unwrap().min;
    let objects = ("objects", Value::RefList(vec![model]));
    scene.run("object.move", &[objects, ("by", Value::Point3(corner))]);

    let object = ("object", Value::Ref(Some(model)));
    scene.run("plate.fill", &[object, ("gap", Value::mm(5.0))]);

    let boxes: Vec<Box3> = scene
        .all()
        .into_iter()
        .map(|model| scene.engine.world_box(model).unwrap())
        .collect();
    assert_eq!(boxes.len(), 4);
    for (index, a) in boxes.iter().enumerate() {
        assert!(a.min.x > -1e-6 && a.min.y > -1e-6, "{a:?}");
        assert!(a.max.x < 100.0 + 1e-6 && a.max.y < 100.0 + 1e-6, "{a:?}");
        for b in &boxes[index + 1..] {
            let apart = (b.min - a.max).max(a.min - b.max);
            assert!(apart.x.max(apart.y) > 5.0 - 1e-6, "{a:?} {b:?}");
        }
    }
}
