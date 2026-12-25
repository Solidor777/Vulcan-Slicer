// SPDX-License-Identifier: AGPL-3.0-only
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use glam::{DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_task::PoolConfig;

use super::*;
use crate::frames::placement;
use crate::project::{Snapshot, ViewState, open, save};
use crate::scene::{PLATE, add_scene_kinds, def, new_document};
use crate::step::{Carries, InputDef, PlacementStep, ShapeStep, StepCall, StepOutput};
use crate::{
    Body, Catalog, Editor, History, KindId, KindSchema, Object, ParamName, ParamSchema, ParamType,
};

/// A folder for one test, moved to the recycle bin when dropped.
struct TempFolder(PathBuf);

impl TempFolder {
    fn new() -> TempFolder {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::SeqCst);
        let name = format!("vulcan-eval-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        TempFolder(folder)
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_io::recycle(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

/// How many shape steps ran, and whether a slow one may end.
#[derive(Default)]
struct Probe {
    runs: AtomicUsize,
    open: AtomicBool,
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    /// Brings in the mesh of its settings.
    Source,
    /// Raises every corner by `by` millimetres.
    Grow,
    /// Places, like a move and turn.
    Place,
}

struct Toy {
    sort: Sort,
    reads: PlacementUse,
    schema: KindSchema,
    inputs: Vec<InputDef>,
    probe: Arc<Probe>,
}

impl StepType for Toy {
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
        match self.sort {
            Sort::Place => Work::Placement(self),
            Sort::Source | Sort::Grow => Work::Shape(self),
        }
    }
}

impl PlacementStep for Toy {
    fn matrix(&self, settings: &ParamValues, frame: DAffine3) -> DAffine3 {
        placement(settings, DVec3::ONE, frame)
    }
}

impl ShapeStep for Toy {
    fn reads(&self) -> PlacementUse {
        self.reads
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        self.probe.runs.fetch_add(1, Ordering::SeqCst);
        let value = |name: &str| call.settings.get(&param(name));
        let bodies = if self.sort == Sort::Source {
            let Some(Value::Mesh(hash)) = value("mesh") else {
                panic!("a source has a mesh");
            };
            Bodies {
                bodies: vec![Body {
                    mesh: call.meshes.get(*hash).unwrap(),
                    placement: DAffine3::IDENTITY,
                    role: BodyRole::Part,
                }],
                frame: DAffine3::IDENTITY,
            }
        } else {
            while value("slow") == Some(&Value::Bool(true))
                && !self.probe.open.load(Ordering::SeqCst)
            {
                call.context.check()?;
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(value("panic") != Some(&Value::Bool(true)), "asked to");
            if value("fail") == Some(&Value::Bool(true)) {
                return Err(StepError::Failed(message("test.failed")));
            }
            let Some(Value::Number { value: by, .. }) = value("by") else {
                panic!("a grow step has a height");
            };
            let mut bodies = Bodies::clone(call.inputs[0].as_ref().unwrap());
            for body in &mut bodies.bodies {
                let mut mesh = Mesh::clone(&body.mesh);
                for corner in &mut mesh.vertices {
                    corner.z += *by as f32;
                }
                body.mesh = Arc::new(mesh);
            }
            bodies
        };
        let top = bodies.bodies[0].mesh.vertices[0].z;
        Ok(StepOutput {
            bodies,
            facts: format!("top {top}"),
            warnings: Vec::new(),
        })
    }
}

fn toy(id: &str, sort: Sort, reads: PlacementUse, probe: &Arc<Probe>) -> Arc<Toy> {
    let flag = |name: &str| {
        let off = Some(Value::Bool(false));
        def(name, name, ParamType::Bool, off, "A switch.")
    };
    let point = |name: &str, ty| {
        let zero = match ty {
            ParamType::Rotation => Value::Rotation(DVec3::ZERO),
            _ => Value::Point3(DVec3::ZERO),
        };
        def(name, name, ty, Some(zero), "Where.")
    };
    let defs = match sort {
        Sort::Source => vec![def("mesh", "Mesh", ParamType::Mesh, None, "The mesh.")],
        Sort::Grow => vec![
            def(
                "by",
                "By",
                ParamType::Number {
                    unit: crate::Unit::Millimetre,
                    min: -1000.0,
                    max: 1000.0,
                },
                Some(Value::mm(1.0)),
                "How far the corners rise.",
            ),
            flag("fail"),
            flag("slow"),
            flag("panic"),
        ],
        Sort::Place => vec![
            point("move", ParamType::Point3),
            point("turn", ParamType::Rotation),
        ],
    };
    let input = InputDef {
        name: ParamName::new("input").unwrap(),
        label: "Input".to_owned(),
        needed: true,
        carries: Carries::Bodies,
    };
    Arc::new(Toy {
        sort,
        reads,
        schema: KindSchema {
            id: KindId::parse(id).unwrap(),
            label: id.to_owned(),
            params: ParamSchema::new(defs).unwrap(),
        },
        inputs: (sort != Sort::Source)
            .then_some(input)
            .into_iter()
            .collect(),
        probe: Arc::clone(probe),
    })
}

struct Rig {
    probe: Arc<Probe>,
    catalog: Arc<Catalog>,
    editor: Editor,
    evaluator: Evaluator,
    model: ObjectId,
    steps: Vec<ObjectId>,
    shown: BTreeMap<ObjectId, ObjectId>,
    meshes: Arc<MeshStore>,
    folder: TempFolder,
}

fn toy_types(probe: &Arc<Probe>) -> StepTypes {
    let mut types = StepTypes::new();
    for (id, sort, reads) in [
        ("test.source", Sort::Source, PlacementUse::Nothing),
        ("test.grow", Sort::Grow, PlacementUse::Nothing),
        ("test.lean", Sort::Grow, PlacementUse::TurnScaleHeight),
        ("test.place", Sort::Place, PlacementUse::Nothing),
    ] {
        types.add(toy(id, sort, reads, probe));
    }
    types
}

fn evaluator(types: StepTypes, meshes: &Arc<MeshStore>) -> Evaluator {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    Evaluator::new(pool, Arc::new(types), Arc::clone(meshes), u64::MAX)
}

/// A model whose steps are a source followed by steps of `kinds`.
fn rig(kinds: &[&str]) -> Rig {
    let probe = Arc::new(Probe::default());
    let types = toy_types(&probe);
    let mut catalog = Catalog::new();
    add_scene_kinds(&mut catalog).unwrap();
    types.add_kinds(&mut catalog).unwrap();
    let document = new_document(&catalog);
    let plate_kind = KindId::parse(PLATE).unwrap();
    let plate = document.objects_of_kind(&plate_kind).next().unwrap().id();
    let catalog = Arc::new(catalog);
    let folder = TempFolder::new();
    let meshes = Arc::new(MeshStore::new(folder.0.join("meshes")));
    let corners = vec![Vec3::ZERO, Vec3::X, Vec3::Y];
    let mesh = Arc::new(Mesh::new(corners, vec![[0, 1, 2]]));
    let hash = mesh.hash();
    meshes.add(hash, mesh);

    let mut editor = Editor::from_parts(document, History::default(), catalog.clone());
    let (model, steps) = editor
        .edit(&message("test.edit"), None, |edit| {
            let values = ParamValues::from([(param("mesh"), Value::Mesh(hash))]);
            let mut steps = vec![edit.insert(&KindId::parse("test.source").unwrap(), values)?];
            for kind in kinds {
                let before = Value::Ref(steps.last().copied());
                let values = ParamValues::from([(param("input"), before)]);
                steps.push(edit.insert(&KindId::parse(kind).unwrap(), values)?);
            }
            let values = ParamValues::from([
                (param("plate"), Value::Ref(Some(plate))),
                (param("last"), Value::Ref(steps.last().copied())),
            ]);
            let model = edit.insert(&KindId::parse(MODEL).unwrap(), values)?;
            Ok::<_, crate::EditError>((model, steps))
        })
        .unwrap();
    let evaluator = evaluator(types, &meshes);
    let mut rig = Rig {
        probe,
        catalog,
        editor,
        evaluator,
        model,
        steps,
        shown: BTreeMap::new(),
        meshes,
        folder,
    };
    rig.settle();
    rig
}

impl Rig {
    fn update(&mut self) {
        self.evaluator.update(self.editor.document(), &self.shown);
    }

    fn settle(&mut self) {
        self.update();
        while !self.evaluator.is_settled() {
            self.evaluator.pump();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn freeze(&mut self, step: ObjectId) {
        for (name, value) in self.evaluator.kept(self.model, step).unwrap() {
            self.set(step, name.as_str(), value);
        }
        self.set(step, "frozen", Value::Bool(true));
        self.settle();
    }

    fn set(&mut self, id: ObjectId, name: &str, value: Value) {
        self.editor
            .edit(&message("test.edit"), None, |edit| {
                edit.set(id, &param(name), value)
            })
            .unwrap();
    }

    /// The runs since the last call, after settling.
    fn runs(&mut self) -> usize {
        self.settle();
        self.probe.runs.swap(0, Ordering::SeqCst)
    }

    fn state(&self, step: usize) -> StepState {
        self.evaluator.state(self.model, self.steps[step]).state
    }

    /// The height of the first corner of what is drawn, and whether it is current.
    fn drawn(&self) -> (f64, bool) {
        let drawn = self.evaluator.drawn(self.model).unwrap();
        let body = &drawn.bodies.bodies[0];
        let corner = body
            .placement
            .transform_point3(body.mesh.vertices[0].as_dvec3());
        (corner.z, drawn.current)
    }
}

const FOUR: [&str; 4] = ["test.grow"; 4];

#[test]
fn changing_step_three_of_five_runs_three_to_five() {
    let mut rig = rig(&FOUR);
    assert_eq!(rig.runs(), 5);
    rig.set(rig.steps[2], "by", Value::mm(2.0));
    assert_eq!(rig.runs(), 3);
    assert_eq!(rig.drawn(), (5.0, true));
}

#[test]
fn a_jump_back_runs_nothing() {
    let mut rig = rig(&FOUR);
    rig.runs();
    rig.shown.insert(rig.model, rig.steps[1]);
    assert_eq!(rig.runs(), 0);
    assert_eq!(rig.drawn(), (1.0, true));
    rig.shown.clear();
    assert_eq!(rig.runs(), 0);
    assert_eq!(rig.drawn(), (4.0, true));
}

#[test]
fn a_sideways_move_does_not_run_a_turn_scale_height_step() {
    let mut rig = rig(&["test.place", "test.lean"]);
    let place = rig.steps[1];
    rig.set(place, "turn", Value::Rotation(DVec3::new(0.3, 0.7, 1.1)));
    rig.runs();
    rig.set(place, "move", Value::Point3(DVec3::new(17.3, -41.9, 0.0)));
    assert_eq!(rig.runs(), 0);
    let moved = rig.evaluator.bodies(rig.model, None).unwrap();
    assert_eq!(moved.frame.translation, DVec3::new(17.3, -41.9, 0.0));
    rig.set(place, "move", Value::Point3(DVec3::new(17.3, -41.9, 5.0)));
    assert_eq!(rig.runs(), 1);
}

#[test]
fn an_off_step_passes_its_input_on() {
    let mut rig = rig(&FOUR);
    rig.runs();
    rig.set(rig.steps[4], "on", Value::Bool(false));
    assert_eq!(rig.runs(), 0);
    assert_eq!(rig.state(4), StepState::Off);
    assert_eq!(rig.drawn(), (3.0, true));
}

#[test]
fn a_frozen_step_keeps_its_result_and_says_when_it_is_old() {
    let mut rig = rig(&["test.grow", "test.grow"]);
    let [_, first, second] = rig.steps[..] else {
        unreachable!()
    };
    rig.freeze(second);
    let info = rig.evaluator.state(rig.model, second);
    assert!(!info.kept_is_old);
    assert_eq!(info.facts, "top 2");
    assert!(info.time.is_some());
    rig.set(first, "by", Value::mm(10.0));
    rig.settle();
    assert!(rig.evaluator.state(rig.model, second).kept_is_old);
    assert_eq!(rig.drawn(), (2.0, true));

    // A placement step passes its input's key on, so only where the result stands tells.
    let mut rig = self::rig(&["test.place", "test.place"]);
    let [_, first, second] = rig.steps[..] else {
        unreachable!()
    };
    rig.freeze(second);
    let along_x = |x| Value::Point3(DVec3::new(x, 0.0, 0.0));
    for (step, moved) in [(first, 5.0), (second, 7.0)] {
        rig.set(step, "move", along_x(moved));
        rig.settle();
        assert!(rig.evaluator.state(rig.model, second).kept_is_old);
        rig.set(step, "move", along_x(0.0));
        rig.settle();
        assert!(!rig.evaluator.state(rig.model, second).kept_is_old);
    }
}

#[test]
fn a_hidden_model_is_worked_out_too() {
    let mut rig = rig(&["test.grow"]);
    rig.runs();
    rig.set(rig.model, "visible", Value::Bool(false));
    rig.set(rig.steps[1], "by", Value::mm(2.0));
    assert_eq!(rig.runs(), 1);
    assert_eq!(rig.state(1), StepState::Ready);
    assert!(rig.evaluator.drawn(rig.model).is_none());
    let bodies = rig.evaluator.bodies(rig.model, None).unwrap();
    assert_eq!(bodies.bodies[0].mesh.vertices[0].z, 2.0);
}

#[test]
fn a_model_in_a_hidden_group_is_not_drawn() {
    let mut rig = rig(&["test.grow"]);
    let model = rig.model;
    let plate = rig.editor.document().object(model).unwrap();
    let plate = plate.value(&param("plate")).unwrap().clone();
    rig.editor
        .edit(&message("test.edit"), None, |edit| {
            let values = ParamValues::from([
                (param("plate"), plate),
                (param("visible"), Value::Bool(false)),
            ]);
            let group = edit.insert(&KindId::parse(crate::scene::GROUP).unwrap(), values)?;
            edit.set(model, &param("parent"), Value::Ref(Some(group)))
        })
        .unwrap();
    rig.settle();
    assert!(rig.evaluator.drawn(model).is_none());
}

#[test]
fn a_failed_step_is_not_retried_and_the_last_good_result_stays() {
    let mut rig = rig(&["test.grow", "test.grow", "test.grow"]);
    rig.runs();
    rig.set(rig.steps[1], "fail", Value::Bool(true));
    assert_eq!(rig.runs(), 1);
    assert_eq!(rig.runs(), 0);
    assert_eq!(rig.state(1), StepState::Failed(message("test.failed")));
    assert_eq!(rig.state(2), StepState::WaitingFor(rig.steps[1]));
    assert_eq!(rig.state(3), StepState::WaitingFor(rig.steps[1]));
    assert_eq!(rig.drawn(), (3.0, false));
}

#[test]
fn an_overtaken_result_is_never_drawn_as_current() {
    let mut rig = rig(&["test.grow"]);
    let grow = rig.steps[1];
    // The result of 5 is ready but not yet taken when the setting moves on.
    rig.set(grow, "by", Value::mm(5.0));
    rig.update();
    std::thread::sleep(Duration::from_millis(100));
    rig.set(grow, "slow", Value::Bool(true));
    rig.set(grow, "by", Value::mm(7.0));
    rig.update();
    assert_eq!(rig.drawn(), (1.0, false));
    rig.probe.open.store(true, Ordering::SeqCst);
    rig.settle();
    assert_eq!(rig.drawn(), (7.0, true));
}

#[test]
fn a_new_step_type_needs_no_core_change() {
    let rig = rig(&["test.grow"]);
    let grow = KindId::parse("test.grow").unwrap();
    let schema = &rig.catalog.kind(&grow).unwrap().params;
    assert!(schema.get(&param("by")).is_some());
    let info = rig.evaluator.state(rig.model, rig.steps[1]);
    assert_eq!(
        (info.state, info.facts.as_str()),
        (StepState::Ready, "top 1")
    );
    let bodies = rig.evaluator.bodies(rig.model, None).unwrap();
    assert_eq!(bodies.bodies[0].mesh.vertices[1], Vec3::new(1.0, 0.0, 1.0));
}

#[test]
fn a_frozen_step_gives_its_kept_result_after_save_and_reopen() {
    let mut rig = rig(&["test.grow"]);
    rig.freeze(rig.steps[1]);
    let path = rig.folder.0.join("a.vulcan");
    let project = Snapshot {
        document: rig.editor.document().clone(),
        history: rig.editor.history().clone(),
        view: ViewState::default(),
    };
    save(&path, &project, &rig.meshes, &mut |_| true).unwrap();
    let meshes = Arc::new(MeshStore::new(rig.folder.0.join("opened")));
    let loaded = open(&path, &rig.catalog, &meshes, &mut |_| true).unwrap();
    let document = loaded.snapshot.document;
    rig.editor = Editor::from_parts(document, History::default(), rig.catalog.clone());
    rig.evaluator = evaluator(toy_types(&rig.probe), &meshes);
    rig.probe.runs.store(0, Ordering::SeqCst);

    // Only the source runs: the frozen step after it has its result already.
    assert_eq!(rig.runs(), 1);
    assert_eq!(rig.drawn(), (1.0, true));
    assert!(!rig.evaluator.state(rig.model, rig.steps[1]).kept_is_old);
}

#[test]
fn a_panicking_step_is_failed_and_the_next_step_type_still_runs() {
    let mut rig = rig(&["test.grow", "test.lean"]);
    rig.set(rig.steps[1], "panic", Value::Bool(true));
    rig.settle();
    assert_eq!(rig.state(1), StepState::Failed(message(CRASHED)));
    assert_eq!(rig.state(2), StepState::WaitingFor(rig.steps[1]));
    rig.set(rig.steps[1], "on", Value::Bool(false));
    rig.settle();
    assert_eq!(rig.state(2), StepState::Ready);
    assert_eq!(rig.drawn(), (1.0, true));
}

#[test]
fn the_key_of_a_step_does_not_change_between_builds() {
    let step = toy(
        "test.grow",
        Sort::Grow,
        PlacementUse::Nothing,
        &Arc::default(),
    );
    let values = ParamValues::from([
        (param("by"), Value::mm(2.5)),
        (param("fail"), Value::Bool(false)),
        (param("slow"), Value::Bool(true)),
        (param("panic"), Value::Bool(false)),
    ]);
    let kind = step.schema.id.clone();
    let object = Object::new(ObjectId::from_raw(1).unwrap(), kind, values);
    let input = (blake3::hash(b"input"), DAffine3::IDENTITY);
    let frame = DAffine3::from_translation(DVec3::new(0.0, 0.0, 4.0));
    let key = step_key(&*step, &object, frame, &[Some(input), None]);
    assert_eq!(
        key.to_hex().as_str(),
        "8b04ec8aff1ecca4e07c0a8fe3a38c5064eae6977544973e23cf6ee0187ae852"
    );
}
