// SPDX-License-Identifier: AGPL-3.0-only
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_geom::{Box3, MeshHash};
use vulcan_graph::frames::Frames;
use vulcan_graph::scene::{self, MODEL, PLACE};
use vulcan_graph::step::StepTypes;
use vulcan_graph::{
    Bodies, Catalog, Editor, History, KindId, Message, ObjectId, ParamValues, QualifiedName, Value,
};
use vulcan_io::MeshStore;

use super::{EditMod, ObjectMod, SelectMod, name};
use crate::{CommandId, Mod, Registry, Selection, Session, Shapes};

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
    fn bodies(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Arc<Bodies>, Message> {
        unimplemented!("no command here reads bodies")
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
                    let mut offset = DAffine3::from_rotation_z(0.3).to_cols_array();
                    offset[9..].copy_from_slice(&at.to_array());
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
