// SPDX-License-Identifier: AGPL-3.0-only
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use glam::{DVec3, Vec3};
use vulcan_geom::{Mesh, Spot};
use vulcan_support::{
    Base, Braces, Group, Landing, Maker, Raft, Shape, SupportSet, SupportTree, SupportType, Tip,
    TreeNode,
};
use vulcan_task::PoolConfig;

use super::*;
use crate::frames::placement;
use crate::project::{Snapshot, ViewState, open, save};
use crate::scene::{self, PLATE, add_scene_kinds, def, new_document};
use crate::step::{
    Carries, InputDef, PlacementStep, PlacementUse, ShapeStep, StepCall, StepOutput,
};
use crate::{
    Body, Catalog, Editor, History, KindId, KindSchema, Object, ParamName, ParamSchema, ParamType,
    Supports,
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
    /// How many times a saving step made its supports.
    made: AtomicUsize,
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
    /// Adds a support body and the description of one tree.
    Prop,
    /// Grows and adds a support body, and keeps the description.
    Save,
}

/// The description of one tree with one tip.
fn one_tree() -> SupportSet {
    let size = SupportType {
        name: "Medium".to_owned(),
        tip_mm: 0.4,
        tip_depth_mm: 0.2,
        head_mm: 2.0,
        trunk_mm: 1.0,
        foot_mm: 4.0,
        foot_height_mm: 1.0,
        widest_trunk_mm: 2.0,
        most_tips: 4,
        distance_mm: 0.5,
        steepest_lean_deg: 45.0,
        small_pillars: false,
    };
    let node = |z, parent, point| TreeNode {
        position: Vec3::new(0.0, 0.0, z),
        radius_mm: 0.5,
        parent,
        point,
        head: None,
    };
    let nodes = vec![node(0.0, None, None), node(5.0, Some(0), Some(0))];
    SupportSet {
        base: Base {
            lift_mm: 5.0,
            raft: Raft::None,
            braces: Braces::None,
            on_model: true,
        },
        passes: 1,
        types: Vec::new(),
        groups: vec![Group {
            size,
            shape: Shape::Tree,
            lean_deg: 45.0,
            spacing_mm: 4.0,
        }],
        tips: vec![Tip {
            spot: Spot {
                at: DVec3::ZERO,
                facing: DVec3::NEG_Z,
                origin: 0,
            },
            maker: Maker::Rule { pass: 0, rule: 1 },
        }],
        trees: vec![SupportTree::new(nodes, 0, Landing::on_part(Vec3::ZERO))],
        braces: Vec::new(),
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: vec![1],
    }
}

struct Toy {
    sort: Sort,
    reads: PlacementUse,
    schema: KindSchema,
    inputs: Vec<InputDef>,
    version: u32,
    probe: Arc<Probe>,
}

impl StepType for Toy {
    fn schema(&self) -> &KindSchema {
        &self.schema
    }

    fn version(&self) -> u32 {
        self.version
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
            Sort::Source | Sort::Grow | Sort::Prop | Sort::Save => Work::Shape(self),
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

    fn saves(&self) -> bool {
        self.sort == Sort::Save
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
                supports: None,
                frame: DAffine3::IDENTITY,
            }
        } else if self.sort == Sort::Prop {
            let mut bodies = Bodies::clone(call.inputs[0].as_ref().unwrap());
            bodies.bodies.push(Body {
                mesh: Arc::clone(&bodies.bodies[0].mesh),
                placement: DAffine3::IDENTITY,
                role: BodyRole::Support,
            });
            bodies.supports = Some(Supports {
                set: Arc::new(one_tree()),
                placement: DAffine3::IDENTITY,
            });
            bodies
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
            if self.sort == Sort::Save {
                let set = match call.saved {
                    Some(saved) => Arc::clone(&saved.set),
                    None => {
                        self.probe.made.fetch_add(1, Ordering::SeqCst);
                        Arc::new(one_tree())
                    }
                };
                bodies.bodies.push(Body {
                    mesh: Arc::clone(&bodies.bodies[0].mesh),
                    placement: DAffine3::IDENTITY,
                    role: BodyRole::Support,
                });
                bodies.supports = Some(Supports {
                    set,
                    placement: DAffine3::IDENTITY,
                });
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
        Sort::Prop => Vec::new(),
        Sort::Source => vec![def("mesh", "Mesh", ParamType::Mesh, None, "The mesh.")],
        Sort::Grow | Sort::Save => vec![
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
        version: 1,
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
    toy_types_with(probe, 1, 1)
}

/// The toy step types, with the saving one at `saving_version` and the others at
/// `earlier_version`.
fn toy_types_with(probe: &Arc<Probe>, saving_version: u32, earlier_version: u32) -> StepTypes {
    let mut types = StepTypes::new();
    for (id, sort, reads) in [
        ("test.source", Sort::Source, PlacementUse::Nothing),
        ("test.grow", Sort::Grow, PlacementUse::Nothing),
        ("test.lean", Sort::Grow, PlacementUse::TurnScaleHeight),
        ("test.place", Sort::Place, PlacementUse::Nothing),
        ("test.prop", Sort::Prop, PlacementUse::TurnScaleHeight),
    ] {
        let mut earlier = toy(id, sort, reads, probe);
        Arc::get_mut(&mut earlier).unwrap().version = earlier_version;
        types.add(earlier);
    }
    let mut saving = toy(
        "test.save",
        Sort::Save,
        PlacementUse::TurnScaleHeight,
        probe,
    );
    Arc::get_mut(&mut saving).unwrap().version = saving_version;
    types.add(saving);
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
        results: rig.evaluator.saved(),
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
    let base = base_key(&*step, &object, frame, &[Some(input), None]);
    let key = versioned(base, step.version());
    assert_eq!(
        key.to_hex().as_str(),
        "489750358cb9aca3aa6a5a84abe14a29c97fabbca0d08506d1ef90e4ac01cfc5"
    );
}

#[test]
fn supports_follow_a_later_place() {
    let mut rig = rig(&["test.prop", "test.place"]);
    let place = rig.steps[2];
    let supports = |rig: &Rig| rig.evaluator.supports(rig.model, None).unwrap().unwrap();
    let before = supports(&rig);
    rig.runs();
    rig.set(place, "move", Value::Point3(DVec3::new(10.0, 5.0, 0.0)));
    assert_eq!(rig.runs(), 0);
    let after = supports(&rig);
    let bodies = rig.evaluator.bodies(rig.model, None).unwrap();
    assert!(Arc::ptr_eq(&before.set, &after.set));
    assert_eq!(after.placement.translation, DVec3::new(10.0, 5.0, 0.0));
    assert_eq!(bodies.bodies[1].role, BodyRole::Support);
    assert_eq!(bodies.bodies[1].placement, after.placement);
    let drawn = rig.evaluator.drawn(rig.model).unwrap();
    assert_eq!(drawn.bodies.supports, Some(after));
}

#[test]
fn a_frozen_step_keeps_its_supports() {
    let mut rig = rig(&["test.place", "test.prop"]);
    let [_, place, prop] = rig.steps[..] else {
        unreachable!()
    };
    rig.set(place, "turn", Value::Rotation(DVec3::new(0.3, 0.4, 0.5)));
    rig.set(place, "move", Value::Point3(DVec3::new(10.0, 5.0, 2.0)));
    rig.settle();
    let before = rig.evaluator.bodies(rig.model, None).unwrap();
    rig.freeze(prop);
    // The frozen step stays where it was, whatever comes before it now.
    rig.set(place, "move", Value::Point3(DVec3::ZERO));
    rig.settle();
    let kept = rig.evaluator.bodies(rig.model, None).unwrap();
    assert_eq!(kept.bodies[1].role, BodyRole::Support);
    let (before, kept) = (before.supports.as_ref(), kept.supports.as_ref());
    let (before, kept) = (before.unwrap(), kept.unwrap());
    assert!(Arc::ptr_eq(&before.set, &kept.set));
    assert!(kept.placement.abs_diff_eq(before.placement, 1e-6));

    reopen(&mut rig, 1, 1);
    let opened = rig.evaluator.bodies(rig.model, None).unwrap();
    assert_eq!(opened.bodies[1].role, BodyRole::Support);
    let opened = opened.supports.as_ref().unwrap();
    assert_eq!(opened.set, kept.set);
    assert!(opened.placement.abs_diff_eq(kept.placement, 1e-6));
}

/// Saves the rig's project and opens it again in a program whose saving step is at `saving` and
/// whose other steps are at `earlier`.
fn reopen(rig: &mut Rig, saving: u32, earlier: u32) {
    let path = rig.folder.0.join("a.vulcan");
    let project = Snapshot {
        document: rig.editor.document().clone(),
        history: rig.editor.history().clone(),
        view: ViewState::default(),
        results: rig.evaluator.saved(),
    };
    save(&path, &project, &rig.meshes, &mut |_| true).unwrap();
    let meshes = Arc::new(MeshStore::new(rig.folder.0.join("opened")));
    let types = toy_types_with(&rig.probe, saving, earlier);
    let mut catalog = Catalog::new();
    add_scene_kinds(&mut catalog).unwrap();
    types.add_kinds(&mut catalog).unwrap();
    rig.catalog = Arc::new(catalog);
    let loaded = open(&path, &rig.catalog, &meshes, &mut |_| true).unwrap();
    let document = loaded.snapshot.document;
    rig.editor = Editor::from_parts(document, History::default(), rig.catalog.clone());
    rig.evaluator = evaluator(types, &meshes);
    rig.evaluator.take_saved(loaded.snapshot.results);
    rig.meshes = meshes;
    rig.probe.made.store(0, Ordering::SeqCst);
    rig.settle();
}

/// A rig whose saving step has its project saved and opened again, by a program whose version of
/// the step is `version`.
fn reopened(version: u32) -> Rig {
    let mut rig = rig(&["test.save"]);
    reopen(&mut rig, version, 1);
    rig
}

impl Rig {
    /// How many times the saving step made its supports, and whether it shows those of another
    /// version.
    fn made(&self) -> (usize, bool) {
        let info = self.evaluator.state(self.model, self.steps[1]);
        (self.probe.made.load(Ordering::SeqCst), info.older_version)
    }

    /// Records the program's versions for the saving step and the steps before it, as working
    /// it out again does.
    fn work_out_again(&mut self) {
        let document = self.editor.document();
        let changes = scene::current_versions(document, &self.catalog, self.steps[1]);
        self.editor
            .edit(&message("test.edit"), None, |edit| {
                for (step, version) in changes {
                    edit.set(step, &param("version"), version)?;
                }
                Ok::<_, crate::EditError>(())
            })
            .unwrap();
        self.settle();
    }
}

#[test]
fn a_project_opens_without_running_the_step() {
    let rig = reopened(1);
    assert_eq!(rig.made(), (0, false));
    assert_eq!(rig.state(1), StepState::Ready);
    assert!(rig.evaluator.supports(rig.model, None).unwrap().is_some());
}

#[test]
fn a_newer_step_keeps_the_saved_supports_until_asked() {
    let mut rig = reopened(2);
    assert_eq!(rig.made(), (0, true));
    rig.work_out_again();
    assert_eq!(rig.made(), (1, false));
    rig.editor.undo().unwrap();
    rig.settle();
    assert_eq!(rig.made(), (1, true));

    // Supports made by a version between the one the step names and the program's.
    rig.set(rig.steps[1], "by", Value::mm(2.0));
    rig.settle();
    assert_eq!(rig.made(), (2, false));
    reopen(&mut rig, 3, 1);
    assert_eq!(rig.made(), (0, true));
}

#[test]
fn a_newer_earlier_step_keeps_the_saved_supports_until_asked() {
    let mut rig = rig(&["test.save"]);
    reopen(&mut rig, 1, 2);
    assert_eq!(rig.made(), (0, true));
    rig.work_out_again();
    assert_eq!(rig.made(), (1, false));
}

#[test]
fn a_run_that_ends_as_stop_is_pressed_still_shows() {
    let mut rig = rig(&["test.save", "test.grow"]);
    let saving = rig.steps[1];
    // A single worker takes the marker only when the run before it has ended.
    rig.evaluator.pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    rig.set(saving, "by", Value::mm(5.0));
    rig.update();
    let after = rig
        .evaluator
        .pool
        .submit(Queue::LivePreview, "test.after", |_| ());
    after.wait();
    rig.evaluator.stop(rig.model, saving);
    while !rig.evaluator.is_settled() {
        rig.evaluator.pump();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(rig.drawn(), (6.0, true));
}

#[test]
fn stop_keeps_the_last_good_result() {
    let mut rig = rig(&["test.save"]);
    let step = rig.steps[1];
    rig.set(step, "slow", Value::Bool(true));
    rig.set(step, "by", Value::mm(5.0));
    rig.update();
    rig.evaluator.stop(rig.model, step);
    assert_eq!(rig.state(1), StepState::Failed(message(STOPPED)));
    rig.settle();
    assert_eq!(rig.drawn(), (1.0, false));
    rig.probe.open.store(true, Ordering::SeqCst);
    rig.set(step, "by", Value::mm(7.0));
    rig.settle();
    assert_eq!(rig.drawn(), (7.0, true));
}
