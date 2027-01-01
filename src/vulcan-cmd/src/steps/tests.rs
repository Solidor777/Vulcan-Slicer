// SPDX-License-Identifier: AGPL-3.0-only
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::{Box3, Mesh};
use vulcan_graph::eval::{Evaluator, ShapeKey, StepState};
use vulcan_graph::project::ViewState;
use vulcan_graph::scene::{self, EDIT_SUPPORTS, IMPORT, MODEL, PLACE, PLATE, SUPPORTS};
use vulcan_graph::step::StepTypes;
use vulcan_graph::{
    Bodies, BodyPart, Catalog, Editor, KindId, Message, ObjectId, ParamValues, Supports, Value,
};
use vulcan_io::MeshStore;
use vulcan_task::{Pool, PoolConfig};

use super::{GraphMod, StepMod, name, register_kind};
use crate::fixtures::cmd;
use crate::{CommandError, Mod, Registrar, Registry, RegistryError, Selection, Session, Shapes};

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
    fn shape_key(&self, _model: ObjectId) -> Option<ShapeKey> {
        None
    }
    fn bodies(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Arc<Bodies>, Message> {
        Err(Message::parse("step.no_step").unwrap())
    }
    fn parts(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Vec<BodyPart>, Message> {
        Err(Message::parse("step.no_step").unwrap())
    }
    fn supports(
        &self,
        _model: ObjectId,
        _step: Option<ObjectId>,
    ) -> Result<Option<Supports>, Message> {
        Err(Message::parse("step.no_step").unwrap())
    }
    fn tools(&self) -> BTreeSet<ObjectId> {
        BTreeSet::new()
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
fn a_step_added_to_a_supported_model_goes_before_its_supports() {
    let (mut session, model, [import, place]) = session();
    let added = |session: &mut Session, kind: &str| {
        run(
            session,
            "step.add",
            &[("kind", Value::Text(kind.to_owned()))],
        );
        session.selected_step().unwrap()
    };
    let supports = added(&mut session, SUPPORTS);
    let repair = added(&mut session, "step.repair");
    let edits = added(&mut session, EDIT_SUPPORTS);
    let chain = scene::steps_of(session.editor().document(), model);
    assert_eq!(chain, [import, place, repair, supports, edits]);
}

#[test]
fn a_place_after_supports_takes_no_tilt_scale_or_height() {
    let (mut session, model, [_, place]) = session();
    let kind = |kind: &str| Value::Text(kind.to_owned());
    run(&mut session, "step.add", &[("kind", kind(SUPPORTS))]);
    let supports = session.selected_step().unwrap();
    let after = Value::Ref(Some(supports));
    run(
        &mut session,
        "step.add",
        &[("kind", kind(PLACE)), ("after", after)],
    );
    let later = session.selected_step().unwrap();
    let meshes = Arc::new(MeshStore::new(
        std::env::temp_dir().join("vulcan-steps-test"),
    ));
    let set = |session: &mut Session, setting: &str, value: Value| {
        let params = ParamValues::from([
            (name("step"), Value::Ref(Some(later))),
            (name("name"), Value::Text(setting.to_owned())),
            (name("value"), value),
        ]);
        session
            .run(&cmd("step.set"), &params, None, &NoShapes, &meshes)
            .map(drop)
    };
    let refusals = [
        ("turn", Value::Rotation(DVec3::X)),
        ("move", Value::Point3(DVec3::Z)),
        ("scale_x", Value::number(2.0)),
    ];
    let refused = |session: &mut Session, key: &str| {
        for (setting, value) in refusals.clone() {
            let Some(CommandError::Failed(message)) = set(session, setting, value).err() else {
                panic!("{setting} is refused with a sentence");
            };
            assert_eq!(message.key().to_string(), key, "{setting}");
        }
    };
    refused(&mut session, "step.set_before_supports");
    set(&mut session, "turn", Value::Rotation(DVec3::Z)).unwrap();
    set(&mut session, "move", Value::Point3(DVec3::X)).unwrap();

    run(
        &mut session,
        "step.remove",
        &[("step", Value::Ref(Some(place)))],
    );
    refused(&mut session, "step.place_with_tools");
    let chain = scene::steps_of(session.editor().document(), model);
    assert_eq!(chain.last(), Some(&later));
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

/// Runs `command` on the session of `session()` and returns what it said.
fn run(session: &mut Session, command: &str, settings: &[(&str, Value)]) -> Vec<Message> {
    let settings: ParamValues = settings
        .iter()
        .map(|(id, value)| (name(id), value.clone()))
        .collect();
    let meshes = Arc::new(MeshStore::new(
        std::env::temp_dir().join("vulcan-steps-test"),
    ));
    session
        .run(&cmd(command), &settings, None, &NoShapes, &meshes)
        .unwrap();
    session.said().to_vec()
}

/// Adds a Place after the last step of `model` and returns it.
fn add_last(session: &mut Session, model: ObjectId) -> ObjectId {
    let last = *scene::steps_of(session.editor().document(), model)
        .last()
        .unwrap();
    let kind = Value::Text(PLACE.to_owned());
    run(
        session,
        "step.add",
        &[("kind", kind), ("after", Value::Ref(Some(last)))],
    );
    session.selected_step().unwrap()
}

#[test]
fn a_wire_says_what_it_cut_off_and_can_put_a_step_at_the_end() {
    let (mut session, model, [import, place]) = session();
    let second = add_last(&mut session, model);
    let third = add_last(&mut session, model);
    let mut wire = |from, to| {
        let said = run(
            &mut session,
            "graph.connect",
            &[
                ("from", Value::Ref(Some(from))),
                ("to", Value::Ref(Some(to))),
                ("input", Value::Text("input".to_owned())),
            ],
        );
        let said: Vec<String> = said
            .iter()
            .map(|message| session.registry().text(message))
            .collect();
        (said, scene::steps_of(session.editor().document(), model))
    };

    let (said, chain) = wire(import, third);
    assert_eq!(said, ["Steps no longer part of : 2."]);
    assert_eq!(chain, [import, third]);

    let (said, chain) = wire(third, place);
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(chain, [import, third, place]);
    assert!(!chain.contains(&second));
}

#[test]
fn a_wire_cannot_put_a_step_that_changes_the_shape_behind_the_supports() {
    let (mut session, model, [import, place]) = session();
    let add = |session: &mut Session, kind: &str, after| {
        let kind = Value::Text(kind.to_owned());
        let settings = [("kind", kind), ("after", Value::Ref(Some(after)))];
        run(session, "step.add", &settings);
        session.selected_step().unwrap()
    };
    let supports = add(&mut session, SUPPORTS, place);
    let hollow = add(&mut session, "step.hollow", import);
    let wire = |from, to| {
        ParamValues::from([
            (name("from"), Value::Ref(Some(from))),
            (name("to"), Value::Ref(Some(to))),
            (name("input"), Value::Text("input".to_owned())),
        ])
    };
    let meshes = Arc::new(MeshStore::new(
        std::env::temp_dir().join("vulcan-steps-test"),
    ));
    // The Hollow leaves the model, so that wiring it to the Supports makes no loop.
    let mut connect =
        |settings| session.run(&cmd("graph.connect"), &settings, None, &NoShapes, &meshes);
    connect(wire(import, place)).unwrap();
    let Err(error) = connect(wire(supports, hollow)) else {
        panic!("the wire was made");
    };

    assert_eq!(
        session.registry().text(&error.message()),
        "Steps that change the shape go before the supports."
    );
    let chain = scene::steps_of(session.editor().document(), model);
    assert_eq!(chain, [import, place, supports]);
}

#[test]
fn a_command_that_would_do_nothing_is_greyed_and_refused() {
    let (mut session, _, [_, place]) = session();
    let reason = |session: &Session, command: &str| {
        let why = session.disabled_reason(&cmd(command));
        why.map(|message| session.registry().text(&message))
    };
    for (command, why) in [
        ("step.remove", "Select a step first."),
        ("step.rename", "Select a step first."),
        ("step.set_colour", "Select a step first."),
        ("step.freeze", "Select a step that is not frozen."),
        ("step.unfreeze", "Select a frozen step first."),
        ("graph.unfold", "Select a folded step first."),
    ] {
        assert_eq!(reason(&session, command).as_deref(), Some(why), "{command}");
    }

    session.select_step(Some(place));
    assert_eq!(reason(&session, "step.freeze"), None);
    let meshes = Arc::new(MeshStore::new(
        std::env::temp_dir().join("vulcan-steps-test"),
    ));
    let named = ParamValues::from([(name("step"), Value::Ref(Some(place)))]);
    let refused = session.run(&cmd("step.unfreeze"), &named, None, &NoShapes, &meshes);
    assert!(matches!(refused, Err(CommandError::Disabled { .. })));
}

#[test]
fn a_fold_stays_in_one_piece_and_goes_with_its_last_step() {
    let (mut session, model, [_, place]) = session();
    let second = add_last(&mut session, model);
    let folded = [
        ("steps", Value::RefList(vec![place, second])),
        ("name", Value::Text("Two".to_owned())),
    ];
    run(&mut session, "graph.fold", &folded);
    let fold_of = |session: &Session, step| {
        let object = session.editor().document().object(step).unwrap();
        object.value(&name("fold")).cloned()
    };
    let fold = fold_of(&session, place);

    let kind = Value::Text(PLACE.to_owned());
    let between = [("kind", kind), ("after", Value::Ref(Some(place)))];
    run(&mut session, "step.add", &between);
    let added = session.selected_step().unwrap();
    assert_eq!(fold_of(&session, added), fold);

    let last = add_last(&mut session, model);
    let to_end = [
        ("step", Value::Ref(Some(added))),
        ("to", Value::Int(i64::MAX)),
    ];
    run(&mut session, "step.move", &to_end);
    assert_eq!(fold_of(&session, last), Some(Value::Ref(None)));
    assert_eq!(fold_of(&session, added), Some(Value::Ref(None)));

    for step in [place, second] {
        run(
            &mut session,
            "step.remove",
            &[("step", Value::Ref(Some(step)))],
        );
    }
    let Some(Value::Ref(Some(fold))) = fold else {
        panic!("{fold:?}");
    };
    assert!(session.editor().document().object(fold).is_none());

    // A fold of one step goes when the step moves into another fold.
    let (mut session, model, [_, first]) = self::session();
    let [extra, second, third] = [(); 3].map(|()| add_last(&mut session, model));
    let fold = |session: &mut Session, steps: Vec<ObjectId>, title: &str| {
        let folded = [
            ("steps", Value::RefList(steps)),
            ("name", Value::Text(title.to_owned())),
        ];
        run(session, "graph.fold", &folded);
    };
    fold(&mut session, vec![first, extra], "One");
    fold(&mut session, vec![second, third], "Two");
    run(
        &mut session,
        "step.remove",
        &[("step", Value::Ref(Some(extra)))],
    );
    let one = fold_of(&session, first);
    let between = [("step", Value::Ref(Some(first))), ("to", Value::Int(3))];
    run(&mut session, "step.move", &between);
    assert_eq!(fold_of(&session, first), fold_of(&session, second));
    let Some(Value::Ref(Some(one))) = one else {
        panic!("{one:?}");
    };
    assert!(session.editor().document().object(one).is_none());

    // A wire that puts a step of a fold past another step leaves the fold in one piece.
    let (mut session, model, [import, first]) = self::session();
    let [second, third] = [(); 2].map(|()| add_last(&mut session, model));
    fold(&mut session, vec![first, second], "One");
    for (from, to) in [(first, third), (third, second)] {
        let wire = [
            ("from", Value::Ref(Some(from))),
            ("to", Value::Ref(Some(to))),
            ("input", Value::Text("input".to_owned())),
        ];
        run(&mut session, "graph.connect", &wire);
    }
    let chain = scene::steps_of(session.editor().document(), model);
    assert_eq!(chain, [import, first, third, second]);
    assert_ne!(fold_of(&session, first), Some(Value::Ref(None)));
    assert_eq!(fold_of(&session, second), Some(Value::Ref(None)));

    // One wire can bring steps in between two longer runs of a fold.
    let (mut session, model, [import, first]) = self::session();
    let [y, z, third, fourth] = [(); 4].map(|()| add_last(&mut session, model));
    let wire = |session: &mut Session, from, to| {
        let settings = [
            ("from", Value::Ref(Some(from))),
            ("to", Value::Ref(Some(to))),
            ("input", Value::Text("input".to_owned())),
        ];
        run(session, "graph.connect", &settings);
    };
    wire(&mut session, first, third);
    fold(&mut session, vec![first, third, fourth], "One");
    wire(&mut session, z, third);
    let chain = scene::steps_of(session.editor().document(), model);
    assert_eq!(chain, [import, first, y, z, third, fourth]);
    for step in [third, fourth] {
        assert_eq!(fold_of(&session, step), Some(Value::Ref(None)));
    }
}

#[test]
fn a_step_cannot_be_added_without_a_model() {
    let mods: [&dyn Mod; 3] = [&SceneKinds, &StepMod, &GraphMod];
    let session = Session::new(Arc::new(Registry::from_mods(mods).unwrap()));

    let why = session.disabled_reason(&cmd("step.add")).unwrap();

    assert_eq!(session.registry().text(&why), "Select a model first.");
}

#[test]
fn fold_says_why_it_cannot_run() {
    let (mut session, model, [import, place]) = session();
    let second = add_last(&mut session, model);
    let meshes = Arc::new(MeshStore::new(
        std::env::temp_dir().join("vulcan-steps-test"),
    ));
    for marked in [vec![], vec![place], vec![import, second]] {
        let settings = ParamValues::from([
            (name("steps"), Value::RefList(marked)),
            (name("name"), Value::Text(String::new())),
        ]);
        let refused = session.run(&cmd("graph.fold"), &settings, None, &NoShapes, &meshes);
        let Err(CommandError::Disabled { reason, .. }) = refused else {
            panic!("fold ran without neighbouring steps");
        };
        assert_eq!(
            session.registry().text(&reason),
            "Mark steps next to each other first."
        );
    }
}

/// A 10 mm cube without one triangle of its top.
fn open_cube() -> Arc<Mesh> {
    let corner = |i: u32| {
        let side = |bit: u32| if i & bit == 0 { 0.0 } else { 10.0 };
        Vec3::new(side(1), side(2), side(4))
    };
    let faces = [
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    Arc::new(Mesh::new((0..8).map(corner).collect(), faces.to_vec()))
}

/// The project of `session()` with the open cube as its mesh and a Repair after the Place, and an
/// evaluator that has settled on it.
struct Repairing {
    session: Session,
    evaluator: Evaluator,
    model: ObjectId,
    place: ObjectId,
    repair: ObjectId,
}

impl Repairing {
    fn new() -> Repairing {
        let (mut session, model, [import, place]) = session();
        let meshes = Arc::new(MeshStore::new(
            std::env::temp_dir().join("vulcan-steps-test"),
        ));
        let mesh = open_cube();
        let hash = mesh.hash();
        meshes.add(hash, mesh);
        run(
            &mut session,
            "step.set",
            &[
                ("step", Value::Ref(Some(import))),
                ("name", Value::Text("mesh".to_owned())),
                ("value", Value::Mesh(hash)),
            ],
        );
        run(
            &mut session,
            "step.add",
            &[
                ("kind", Value::Text("step.repair".to_owned())),
                ("after", Value::Ref(Some(place))),
            ],
        );
        let repair = session.selected_step().unwrap();
        let mut types = StepTypes::new();
        vulcan_ops::register(&mut types);
        let pool = Pool::new(PoolConfig {
            workers: 2,
            screen_workers: 0,
        });
        let evaluator = Evaluator::new(pool, Arc::new(types), meshes, u64::MAX);
        let mut repairing = Repairing {
            session,
            evaluator,
            model,
            place,
            repair,
        };
        repairing.settle();
        repairing
    }

    fn settle(&mut self) {
        self.evaluator.update(
            self.session.editor().document(),
            &BTreeMap::new(),
            &std::collections::BTreeSet::new(),
        );
        while !self.evaluator.is_settled() {
            self.evaluator.pump();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn set(&mut self, step: ObjectId, setting: &str, value: Value) {
        run(
            &mut self.session,
            "step.set",
            &[
                ("step", Value::Ref(Some(step))),
                ("name", Value::Text(setting.to_owned())),
                ("value", value),
            ],
        );
        self.settle();
    }

    fn mesh(&self) -> Arc<Mesh> {
        let bodies = self.evaluator.bodies(self.model, None).unwrap();
        Arc::clone(&bodies.bodies[0].mesh)
    }
}

#[test]
fn repair_fills_a_hole_and_says_so() {
    let repairing = Repairing::new();
    let info = repairing.evaluator.state(repairing.model, repairing.repair);
    assert_eq!(info.state, StepState::Ready);
    assert_eq!(info.facts, "1 hole filled");
    assert_eq!(repairing.mesh().faces.len(), 12);
}

#[test]
fn a_model_that_stays_open_fails_with_its_edges() {
    let mut repairing = Repairing::new();
    let good = repairing.mesh();
    repairing.set(repairing.repair, "fill_holes", Value::Bool(false));
    let info = repairing.evaluator.state(repairing.model, repairing.repair);
    let StepState::Failed(why) = info.state else {
        panic!("the step did not fail: {:?}", info.state);
    };
    assert_eq!(why.key().to_string(), "ops.still_open");
    assert_eq!(why.args().get(&name("count")), Some(&Value::Int(3)));
    assert_eq!(info.marks.len(), 3);
    let drawn = repairing.evaluator.drawn(repairing.model).unwrap();
    assert!(Arc::ptr_eq(&drawn.bodies.bodies[0].mesh, &good));
}

#[test]
fn moving_a_model_does_not_repair_it_again() {
    let mut repairing = Repairing::new();
    let before = repairing.mesh();
    let sideways = Value::Point3(DVec3::new(20.0, 0.0, 0.0));
    repairing.set(repairing.place, "move", sideways);
    assert!(Arc::ptr_eq(&repairing.mesh(), &before));
}
