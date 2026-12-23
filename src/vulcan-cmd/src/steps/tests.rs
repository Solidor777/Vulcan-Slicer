// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::{Box3, Mesh};
use vulcan_graph::project::ViewState;
use vulcan_graph::scene::{self, IMPORT, MODEL, PLACE, PLATE};
use vulcan_graph::{Bodies, Catalog, Editor, KindId, Message, ObjectId, ParamValues, Value};
use vulcan_io::MeshStore;

use super::{GraphMod, StepMod, name, register_kind};
use crate::fixtures::cmd;
use crate::{Mod, Registrar, Registry, RegistryError, Selection, Session, Shapes};

struct SceneKinds;

impl Mod for SceneKinds {
    fn namespace(&self) -> &str {
        "scene"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let mut catalog = Catalog::default();
        scene::add_scene_kinds(&mut catalog).map_err(RegistryError::Catalog)?;
        for kind in [MODEL, PLATE] {
            register_kind(
                registrar,
                catalog.kind(&KindId::parse(kind).unwrap()).unwrap(),
            )?;
        }
        Ok(())
    }
}

struct NoShapes;

impl Shapes for NoShapes {
    fn world_box(&self, _model: ObjectId) -> Option<Box3> {
        None
    }
    fn start_frame(&self, _node: ObjectId) -> DAffine3 {
        DAffine3::IDENTITY
    }
    fn frame_before(&self, _model: ObjectId, _step: ObjectId) -> DAffine3 {
        DAffine3::IDENTITY
    }
    fn end_frame(&self, _model: ObjectId) -> DAffine3 {
        DAffine3::IDENTITY
    }
    fn passed_frame(&self, _node: ObjectId) -> DAffine3 {
        DAffine3::IDENTITY
    }
    fn kept(&self, _model: ObjectId, _step: ObjectId) -> Result<ParamValues, Message> {
        Ok(ParamValues::new())
    }
    fn bodies(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Arc<Bodies>, Message> {
        Err(Message::parse("step.no_step").unwrap())
    }
}

/// A session whose project holds one selected model with an Import and a Place.
fn session() -> (Session, ObjectId, [ObjectId; 2]) {
    let mods: [&dyn Mod; 3] = [&SceneKinds, &StepMod, &GraphMod];
    let registry = Arc::new(Registry::from_mods(mods).unwrap());
    let mut editor = Editor::new(Arc::clone(registry.catalog()));
    let label = Message::parse("step.add").unwrap();
    let kind = |id: &str| KindId::parse(id).unwrap();
    let (model, steps) = editor
        .edit(&label, None, |tx| {
            let plate = tx.insert(&kind(PLATE), ParamValues::new())?;
            let import = tx.insert(
                &kind(IMPORT),
                ParamValues::from([
                    (name("mesh"), Value::Mesh(Mesh::default().hash())),
                    (name("file_name"), Value::Text("a.stl".to_owned())),
                    (name("reference_point"), Value::Point3(Default::default())),
                ]),
            )?;
            let place = tx.insert(
                &kind(PLACE),
                ParamValues::from([(name("input"), Value::Ref(Some(import)))]),
            )?;
            let model = tx.insert(
                &kind(MODEL),
                ParamValues::from([
                    (name("plate"), Value::Ref(Some(plate))),
                    (name("last"), Value::Ref(Some(place))),
                ]),
            )?;
            Ok::<_, vulcan_graph::EditError>((model, [import, place]))
        })
        .unwrap();
    let mut session = Session::new(registry);
    session.set_project(editor, None, ViewState::default(), Vec::new());
    session.set_selection(Selection::from_ids([model]));
    (session, model, steps)
}

#[test]
fn a_step_shown_puts_the_next_new_step_after_it() {
    let (mut session, model, [import, place]) = session();
    let meshes = Arc::new(MeshStore::new(
        std::env::temp_dir().join("vulcan-steps-test"),
    ));
    session.show_step(model, Some(import));
    let mut add = || {
        let kind = ParamValues::from([(name("kind"), Value::Text(PLACE.to_owned()))]);
        session
            .run(&cmd("step.add"), &kind, None, &NoShapes, &meshes)
            .unwrap();
        session.shown()[&model]
    };
    let first = add();
    let second = add();
    let chain = scene::steps_of(session.editor().document(), model);
    assert_eq!(chain, [import, first, second, place]);
}

#[test]
fn linked_scale_changes_all_three() {
    let (mut session, _, [_, place]) = session();
    let meshes = Arc::new(MeshStore::new(
        std::env::temp_dir().join("vulcan-steps-test"),
    ));
    let set = |session: &mut Session, setting: &str, value: Value| {
        let params = ParamValues::from([
            (name("step"), Value::Ref(Some(place))),
            (name("name"), Value::Text(setting.to_owned())),
            (name("value"), value),
        ]);
        session
            .run(&cmd("step.set"), &params, None, &NoShapes, &meshes)
            .unwrap();
    };
    let factors = |session: &Session| {
        let object = session.editor().document().object(place).unwrap();
        ["scale_x", "scale_y", "scale_z"].map(|factor| object.value(&name(factor)).cloned())
    };
    let numbers = |values: [f64; 3]| values.map(|value| Some(Value::number(value)));

    set(&mut session, "scale_linked", Value::Bool(false));
    set(&mut session, "scale_y", Value::number(1.5));
    set(&mut session, "scale_linked", Value::Bool(true));
    assert_eq!(factors(&session), numbers([1.0, 1.5, 1.0]));
    set(&mut session, "scale_x", Value::number(2.0));
    assert_eq!(factors(&session), numbers([2.0, 3.0, 2.0]));

    set(&mut session, "scale_linked", Value::Bool(false));
    set(&mut session, "scale_x", Value::number(4.0));
    assert_eq!(factors(&session), numbers([4.0, 3.0, 2.0]));
}
