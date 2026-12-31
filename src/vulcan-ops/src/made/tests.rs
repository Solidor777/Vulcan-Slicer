// SPDX-License-Identifier: AGPL-3.0-only
//! What the tests of the steps that change a shape share: a project worked out by the evaluator,
//! and meshes to put into it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::built_in_name as name;
use vulcan_graph::eval::Evaluator;
use vulcan_graph::scene::{
    IMPORT, MODEL, PLATE, add_scene_kinds, insert_step, new_document, split_off,
};
use vulcan_graph::step::StepTypes;
use vulcan_graph::{
    Bodies, BodyRole, Catalog, Editor, History, KindId, Message, ObjectId, ParamValues,
    Transaction, Value,
};
use vulcan_io::MeshStore;
use vulcan_task::{Pool, PoolConfig};

use crate::supports::volume_mm3;

/// A folder that goes to the recycle bin.
struct TempFolder(PathBuf);

impl Drop for TempFolder {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_io::recycle(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

/// A project with its evaluator.
pub(crate) struct Rig {
    pub(crate) editor: Editor,
    pub(crate) evaluator: Evaluator,
    meshes: Arc<MeshStore>,
    plate: ObjectId,
    _folder: TempFolder,
}

impl Rig {
    pub(crate) fn new() -> Rig {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::SeqCst);
        let folder = TempFolder(
            std::env::temp_dir().join(format!("vulcan-shapes-{}-{number}", std::process::id())),
        );
        std::fs::create_dir_all(&folder.0).unwrap();
        let mut types = StepTypes::new();
        crate::register(&mut types);
        let mut catalog = Catalog::new();
        add_scene_kinds(&mut catalog).unwrap();
        types.add_kinds(&mut catalog).unwrap();
        let document = new_document(&catalog);
        let plate_kind = KindId::parse(PLATE).unwrap();
        let plate = document.objects_of_kind(&plate_kind).next().unwrap().id();
        let meshes = Arc::new(MeshStore::new(folder.0.join("meshes")));
        let pool = Pool::new(PoolConfig {
            workers: 2,
            screen_workers: 0,
        });
        let evaluator = Evaluator::new(pool, Arc::new(types), Arc::clone(&meshes), u64::MAX);
        let editor = Editor::from_parts(document, History::default(), Arc::new(catalog));
        Rig {
            editor,
            evaluator,
            meshes,
            plate,
            _folder: folder,
        }
    }

    /// Edits the project and works out what changed.
    pub(crate) fn edit<T>(&mut self, change: impl FnOnce(&mut Transaction<'_>) -> T) -> T {
        let message = Message::parse("test.edit").unwrap();
        let made = self
            .editor
            .edit(&message, None, |edit| {
                Ok::<_, vulcan_graph::EditError>(change(edit))
            })
            .unwrap();
        self.evaluator.update(
            self.editor.document(),
            &BTreeMap::new(),
            &std::collections::BTreeSet::new(),
        );
        while !self.evaluator.is_settled() {
            self.evaluator.pump();
            std::thread::sleep(Duration::from_millis(1));
        }
        made
    }

    /// A model of `mesh`, with its Import.
    pub(crate) fn model(&mut self, mesh: Mesh) -> (ObjectId, ObjectId) {
        let hash = mesh.hash();
        self.meshes.add(hash, Arc::new(mesh));
        let plate = self.plate;
        self.edit(|edit| {
            let values = ParamValues::from([
                (name("file_name"), Value::Text("test.stl".to_owned())),
                (name("mesh"), Value::Mesh(hash)),
                (name("reference_point"), Value::Point3(DVec3::ZERO)),
            ]);
            let import = edit
                .insert(&KindId::parse(IMPORT).unwrap(), values)
                .unwrap();
            let values = ParamValues::from([
                (name("plate"), Value::Ref(Some(plate))),
                (name("last"), Value::Ref(Some(import))),
            ]);
            let model = edit.insert(&KindId::parse(MODEL).unwrap(), values).unwrap();
            (model, import)
        })
    }

    /// A step of kind `kind` with `settings` after `after`.
    pub(crate) fn step(
        &mut self,
        model: ObjectId,
        after: ObjectId,
        kind: &str,
        settings: &[(&str, Value)],
    ) -> ObjectId {
        let values: ParamValues = settings
            .iter()
            .map(|(id, value)| (name(id), value.clone()))
            .collect();
        self.edit(|edit| {
            let step = edit.insert(&KindId::parse(kind).unwrap(), values).unwrap();
            insert_step(edit, model, step, Some(after)).unwrap();
            step
        })
    }

    /// The model of the other pieces of `step`, a step of `model`.
    pub(crate) fn other_model(&mut self, model: ObjectId, step: ObjectId) -> ObjectId {
        self.edit(|edit| split_off(edit, model, step, "other", DVec3::ZERO).unwrap())
    }

    pub(crate) fn set(&mut self, id: ObjectId, setting: &str, value: Value) {
        self.edit(|edit| edit.set(id, &name(setting), value).unwrap());
    }

    pub(crate) fn mark(&self, step: ObjectId) -> u32 {
        let object = self.editor.document().object(step).unwrap();
        match object.value(&name("mark")) {
            Some(Value::Int(mark)) => u32::try_from(*mark).unwrap(),
            _ => panic!("the step has a mark"),
        }
    }

    /// The bodies of `model` after `step`, all of whose steps must have a result.
    pub(crate) fn bodies(&self, model: ObjectId, step: ObjectId) -> Arc<Bodies> {
        let state = self.evaluator.state(model, step);
        self.evaluator
            .bodies(model, Some(step))
            .unwrap_or_else(|why| panic!("no result: {why:?}, {:?}", state.state))
    }
}

/// The mesh of the body of `role`, on the plate.
pub(crate) fn placed(bodies: &Bodies, role: BodyRole) -> Mesh {
    let body = bodies.bodies.iter().find(|body| body.role == role).unwrap();
    let mut mesh = Mesh::clone(&body.mesh);
    for corner in &mut mesh.vertices {
        *corner = body.placement.transform_point3(corner.as_dvec3()).as_vec3();
    }
    mesh
}

/// The volume of all bodies, mm³.
pub(crate) fn volume(bodies: &Bodies) -> f64 {
    bodies
        .bodies
        .iter()
        .map(|body| volume_mm3(&body.mesh, &DAffine3::IDENTITY))
        .sum()
}

/// A closed prism round the upright axis through `middle`, with its corners on a circle of
/// `radius`, from the height of `middle` up by `height`.
pub(crate) fn prism(middle: Vec3, radius: f32, height: f32, sides: u32) -> Mesh {
    let mut corners = Vec::new();
    for z in [0.0, height] {
        for side in 0..sides {
            let angle = std::f32::consts::TAU * (side as f32 + 0.5) / sides as f32;
            corners.push(middle + Vec3::new(radius * angle.cos(), radius * angle.sin(), z));
        }
    }
    let mut faces = Vec::new();
    for side in 0..sides {
        let next = (side + 1) % sides;
        faces.push([side, next, next + sides]);
        faces.push([side, next + sides, side + sides]);
    }
    for side in 1..sides - 1 {
        faces.push([0, side + 1, side]);
        faces.push([sides, sides + side, sides + side + 1]);
    }
    Mesh::new(corners, faces)
}

/// The box from `low` to `high`.
pub(crate) fn cuboid(low: Vec3, high: Vec3) -> Mesh {
    let corners = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { low.x } else { high.x },
                if i & 2 == 0 { low.y } else { high.y },
                if i & 4 == 0 { low.z } else { high.z },
            )
        })
        .collect();
    let faces = vec![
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
    Mesh::new(corners, faces)
}
