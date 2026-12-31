// SPDX-License-Identifier: AGPL-3.0-only
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use glam::{DAffine3, Vec3};
use vulcan_geom::{Box3, Mesh};
use vulcan_io::MeshStore;
use vulcan_task::{Pool, PoolConfig};

use super::*;
use crate::eval::Evaluator;
use crate::frames::{Frames, placement};
use crate::scene::{add_scene_kinds, def, insert_step, new_document, remove_step};
use crate::step::{
    Carries, InputDef, InputFrom, PlacementStep, PlacementUse, ShapeStep, StepCall, StepError,
    StepOutput, StepType, StepTypes, Work,
};
use crate::{
    Bodies, Body, BodyRole, Catalog, Editor, History, KindId, KindSchema, Message, ParamName,
    ParamSchema, ParamType, Unit,
};

const SOURCE: &str = "test.source";

/// A Place, or a step that brings in the mesh of its settings.
struct Toy {
    schema: KindSchema,
    inputs: Vec<InputDef>,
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
        if self.inputs.is_empty() {
            Work::Shape(self)
        } else {
            Work::Placement(self)
        }
    }
}

impl PlacementStep for Toy {
    fn matrix(&self, settings: &ParamValues, frame: DAffine3) -> DAffine3 {
        let factor = |name: &str| match settings.get(&param(name)) {
            Some(Value::Number { value, .. }) => *value,
            _ => 1.0,
        };
        let scale = DVec3::new(factor("scale_x"), factor("scale_y"), factor("scale_z"));
        placement(settings, scale, frame)
    }
}

impl ShapeStep for Toy {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Nothing
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let Some(Value::Mesh(hash)) = call.settings.get(&param("mesh")) else {
            panic!("a source has a mesh");
        };
        let body = Body {
            mesh: call.meshes.get(*hash).unwrap(),
            placement: DAffine3::IDENTITY,
            role: BodyRole::Part,
            skin: None,
        };
        Ok(StepOutput {
            bodies: Bodies {
                bodies: vec![body],
                spare: Vec::new(),
                supports: None,
                frame: DAffine3::IDENTITY,
            },
            facts: String::new(),
            warnings: Vec::new(),
            places: Vec::new(),
        })
    }
}

fn types() -> StepTypes {
    let toy = |id: &str, params, inputs| {
        Arc::new(Toy {
            schema: KindSchema {
                id: KindId::parse(id).unwrap(),
                label: id.to_owned(),
                params: ParamSchema::new(params).unwrap(),
            },
            inputs,
        })
    };
    let point = |name: &str| {
        let zero = Some(Value::Point3(DVec3::ZERO));
        def(name, name, ParamType::Point3, zero, "Where.")
    };
    let factor = |name: &str| {
        let ty = ParamType::Number {
            unit: Unit::Dimensionless,
            min: 0.0001,
            max: 10000.0,
        };
        def(name, name, ty, Some(Value::number(1.0)), "A factor.")
    };
    let turn = def(
        "turn",
        "Turn",
        ParamType::Rotation,
        Some(Value::Rotation(DVec3::ZERO)),
        "Turns.",
    );
    let placing = vec![
        point("move"),
        turn,
        factor("scale_x"),
        factor("scale_y"),
        factor("scale_z"),
        point("pivot"),
    ];
    let input = InputDef {
        name: ParamName::new("input").unwrap(),
        label: "Input".to_owned(),
        needed: true,
        carries: Carries::Bodies,
        from: InputFrom::Step,
    };
    let mesh = def("mesh", "Mesh", ParamType::Mesh, None, "The mesh.");
    let mut types = StepTypes::new();
    types.add(toy(SOURCE, vec![mesh], Vec::new()));
    types.add(toy(PLACE, placing, vec![input.clone()]));
    // Frames pass a shape step by, as they do a Place with no settings.
    types.add(toy(SUPPORTS, Vec::new(), vec![input]));
    types
}

fn label() -> Message {
    Message::parse("test.edit").unwrap()
}

/// A model of a source and a Place, the source's box centred on the origin.
struct Rig {
    types: StepTypes,
    editor: Editor,
    evaluator: Evaluator,
    model: ObjectId,
    place: ObjectId,
    folder: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if self.folder.exists()
            && let Err(error) = vulcan_io::recycle(&self.folder)
        {
            eprintln!("{} stays: {error}", self.folder.display());
        }
    }
}

impl Rig {
    fn new() -> Rig {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::SeqCst);
        let name = format!("vulcan-copies-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let types = types();
        let mut catalog = Catalog::new();
        add_scene_kinds(&mut catalog).unwrap();
        types.add_kinds(&mut catalog).unwrap();
        let document = new_document(&catalog);
        let plate = document.objects().next().unwrap().id();
        let meshes = Arc::new(MeshStore::new(folder.join("meshes")));
        let corners = vec![
            Vec3::new(-1.0, -2.0, -3.0),
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, -2.0, 0.0),
        ];
        let mesh = Arc::new(Mesh::new(corners, vec![[0, 1, 2]]));
        let hash = mesh.hash();
        meshes.add(hash, mesh);
        let mut editor = Editor::from_parts(document, History::default(), Arc::new(catalog));
        let (model, place) = editor
            .edit(&label(), None, |edit| {
                let values = ParamValues::from([(param("mesh"), Value::Mesh(hash))]);
                let source = edit.insert(&kind(SOURCE), values)?;
                let values = ParamValues::from([(param("input"), Value::Ref(Some(source)))]);
                let place = edit.insert(&kind(PLACE), values)?;
                let values = ParamValues::from([
                    (param("plate"), Value::Ref(Some(plate))),
                    (param("last"), Value::Ref(Some(place))),
                ]);
                let model = edit.insert(&kind(MODEL), values)?;
                Ok::<_, EditError>((model, place))
            })
            .unwrap();
        let pool = Pool::new(PoolConfig {
            workers: 2,
            screen_workers: 0,
        });
        let evaluator = Evaluator::new(pool, Arc::new(types.clone()), meshes, u64::MAX);
        let mut rig = Rig {
            types,
            editor,
            evaluator,
            model,
            place,
            folder,
        };
        rig.settle();
        rig
    }

    fn settle(&mut self) {
        self.evaluator.update(
            self.editor.document(),
            &BTreeMap::new(),
            &std::collections::BTreeSet::new(),
        );
        while !self.evaluator.is_settled() {
            self.evaluator.pump();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn edit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> Result<R, EditError>) -> R {
        let made = self.editor.edit(&label(), None, f).unwrap();
        self.settle();
        made
    }

    fn copy(&mut self) -> ObjectId {
        let model = self.model;
        let spot = CopySpot {
            turn: 0.0,
            shift: DVec3::new(20.0, 0.0, 0.0),
        };
        self.edit(|edit| add_copies(edit, model, &[spot]))[0]
    }

    /// Doubles the size in the Place `step`.
    fn double(&mut self, step: ObjectId) {
        self.edit(|edit| {
            for name in ["scale_x", "scale_y", "scale_z"] {
                edit.set(step, &param(name), Value::number(2.0))?;
            }
            Ok(())
        });
    }

    fn world_box(&self, model: ObjectId) -> Box3 {
        let bodies = self.evaluator.bodies(model, None).unwrap();
        let body = &bodies.bodies[0];
        let corners = body
            .mesh
            .vertices
            .iter()
            .map(|corner| body.placement.transform_point3(corner.as_dvec3()).as_vec3());
        let corners: Vec<Vec3> = corners.collect();
        let min = corners.iter().copied().reduce(Vec3::min).unwrap();
        let max = corners.iter().copied().reduce(Vec3::max).unwrap();
        Box3 {
            min: min.as_dvec3(),
            max: max.as_dvec3(),
        }
    }
}

#[test]
fn a_shared_step_changed_shows_on_both_copies() {
    let mut rig = Rig::new();
    let copy = rig.copy();
    let models = [rig.model, copy];
    let before = models.map(|model| rig.world_box(model));

    let shared = shared_place(rig.editor.document(), copy).unwrap();
    rig.double(shared);

    for (model, before) in models.into_iter().zip(before) {
        let after = rig.world_box(model);
        assert!(after.size().abs_diff_eq(before.size() * 2.0, 1e-5));
        assert!(after.centre().abs_diff_eq(before.centre(), 1e-5));
    }
}

#[test]
fn splitting_a_place_moves_nothing() {
    let mut rig = Rig::new();
    let (model, place) = (rig.model, rig.place);
    rig.edit(|edit| {
        let turn = Value::Rotation(DVec3::new(0.3, 0.4, 0.5));
        edit.set(place, &param("turn"), turn)?;
        for name in ["scale_x", "scale_y", "scale_z"] {
            edit.set(place, &param(name), Value::number(1.5))?;
        }
        let shift = Value::Point3(DVec3::new(10.0, 20.0, 5.0));
        edit.set(place, &param("move"), shift)?;
        edit.set(
            place,
            &param("pivot"),
            Value::Point3(DVec3::new(1.0, -2.0, 3.0)),
        )
    });
    let end = |rig: &Rig| Frames::of(rig.editor.document(), &rig.types).end(model);
    let before = end(&rig);

    rig.copy();

    assert_eq!(steps_of(rig.editor.document(), model).len(), 3);
    assert!(end(&rig).abs_diff_eq(before, 1e-9));
}

#[test]
fn a_new_step_goes_before_every_own_place() {
    let mut rig = Rig::new();
    let copy = rig.copy();
    let model = rig.model;
    let own = [model, copy].map(|model| own_place(rig.editor.document(), model).unwrap());

    let new = rig.edit(|edit| {
        let new = edit.insert(&kind(PLACE), ParamValues::new())?;
        insert_step(edit, model, new, Some(own[0]))?;
        Ok(new)
    });

    for (model, own) in [model, copy].into_iter().zip(own) {
        let chain = steps_of(rig.editor.document(), model);
        assert_eq!(chain[chain.len() - 2..], [new, own]);
    }
}

#[test]
fn a_separated_copy_keeps_its_shape_and_ignores_later_edits() {
    let mut rig = Rig::new();
    let copy = rig.copy();
    let before = rig.world_box(copy);

    rig.edit(|edit| separate(edit, copy));
    assert_eq!(rig.world_box(copy), before);
    let place = rig.place;
    rig.double(place);

    assert_eq!(rig.world_box(copy), before);
}

#[test]
fn removing_the_first_model_keeps_the_copy() {
    let mut rig = Rig::new();
    let copy = rig.copy();
    let model = rig.model;
    let before = rig.world_box(copy);
    let own = own_place(rig.editor.document(), model).unwrap();

    rig.edit(|edit| {
        hand_over(edit, model)?;
        edit.remove(model)?;
        remove_step(edit, own)
    });

    let document = rig.editor.document();
    assert_eq!(set_of(document, copy), [copy]);
    assert_eq!(target(document, copy, &param("copy_of")), None);
    assert_eq!(rig.world_box(copy), before);
}

#[test]
fn adding_supports_to_one_model_splits_its_place_and_moves_nothing() {
    let mut rig = Rig::new();
    let (model, place) = (rig.model, rig.place);
    rig.edit(|edit| {
        let turn = Value::Rotation(DVec3::new(0.3, 0.4, 0.5));
        edit.set(place, &param("turn"), turn)?;
        let shift = Value::Point3(DVec3::new(10.0, 20.0, 5.0));
        edit.set(place, &param("move"), shift)?;
        edit.set(
            place,
            &param("pivot"),
            Value::Point3(DVec3::new(1.0, 2.0, 3.0)),
        )
    });
    let end = |rig: &Rig| Frames::of(rig.editor.document(), &rig.types).end(model);
    let before = end(&rig);
    let supports = rig.edit(|edit| add_supports(edit, model, ParamValues::new()));
    assert!(end(&rig).abs_diff_eq(before, 1e-9));
    let document = rig.editor.document();
    let chain = steps_of(document, model);
    let own = chain[3];
    assert_eq!(chain[1..], [place, supports, own]);
    assert_eq!(own_place(document, model), Some(own));
    assert_eq!(shared_place(document, model), Some(place));
}
