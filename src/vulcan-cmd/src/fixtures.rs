// SPDX-License-Identifier: GPL-3.0-only
//! Test fixtures: a small mod of text notes, a mod that clashes with it, and helpers that parse
//! names.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::scene::{self, MODEL};
use vulcan_graph::step::StepType;
use vulcan_graph::{
    KindId, KindSchema, ObjectId, ParamSchema, ParamValues, QualifiedName, Value,
    built_in_name as name,
};
use vulcan_io::write_stl;
use vulcan_profile::{Library, photon_p1_max};
use vulcan_task::PoolConfig;

use crate::engine::{Engine, EngineConfig};

use crate::{
    CommandDef, CommandError, CommandId, JobState, KeyChord, MessageDef, Mod, Registrar,
    RegistryError,
};

/// The command id `text`.
pub(crate) fn cmd(text: &str) -> CommandId {
    CommandId::parse(text).unwrap()
}

/// Picks the built-in Anycubic Photon P1 Max as the printer of new projects, for an engine that
/// then opens with the data folder `data`.
pub(crate) fn pick_printer(data: &Path) {
    let name = photon_p1_max().name;
    let mut library = Library::open(&data.join("profiles"));
    library.pick_machine(&name).unwrap();
}

/// The qualified name `text`.
pub(crate) fn qn(text: &str) -> QualifiedName {
    QualifiedName::parse(text).unwrap()
}

/// Registers one kind, `geo.note`, a command that inserts it, one that does nothing and one
/// message, in namespace `geo`.
pub(crate) struct GeoMod;

impl Mod for GeoMod {
    fn namespace(&self) -> &str {
        "geo"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.kind(KindSchema {
            id: KindId::parse("geo.note").unwrap(),
            label: "Note".into(),
            params: ParamSchema::empty(),
        })?;
        registrar.command(
            CommandDef::new(cmd("geo.add_note"), "Add note", |context, _params| {
                let note = KindId::parse("geo.note").unwrap();
                context.edit(|tx| Ok(tx.insert(&note, ParamValues::new())?))?;
                Ok(())
            })
            .with_shortcut(KeyChord::parse("Mod+Shift+N").unwrap()),
        )?;
        registrar.command(CommandDef::new(
            cmd("geo.never"),
            "Never",
            |_context, _params| Ok(()),
        ))?;
        registrar.message(MessageDef::new(qn("geo.refused"), "The note was refused."))
    }
}

/// Registers a command whose default shortcut is one of `GeoMod`'s.
pub(crate) struct ClashMod;

impl Mod for ClashMod {
    fn namespace(&self) -> &str {
        "clash"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.command(
            CommandDef::new(cmd("clash.add"), "Clash add", |_context, _params| Ok(()))
                .with_shortcut(KeyChord::parse("Mod+Shift+N").unwrap()),
        )
    }
}

/// A folder of one test, recycled when the test ends.
pub(crate) struct Folder(pub(crate) PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        // A folder the bin does not take stays in the system's temporary folder, where it changes
        // the outcome of no test.
        vulcan_io::recycle(&self.0).ok();
    }
}

/// An engine with one imported model for each box. The fields drop in this order, so the engine
/// has let go of the folder when it is recycled.
pub(crate) struct Scene {
    pub(crate) engine: Engine,
    /// The models, in the order of their boxes.
    pub(crate) models: Vec<ObjectId>,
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

pub(crate) fn link(model: ObjectId) -> Value {
    Value::Ref(Some(model))
}

/// The place `at` of an imported surface that faces `facing`, as a setting.
pub(crate) fn spot(at: impl Into<DVec3>, facing: DVec3) -> Value {
    Value::Spot {
        at: at.into(),
        facing,
        origin: 0,
    }
}

impl Scene {
    pub(crate) fn new(test: &str, sizes: &[Vec3]) -> Scene {
        Scene::with(test, sizes, Vec::new(), Vec::new())
    }

    /// The same, in an engine that has the mods and step types given besides its own.
    pub(crate) fn with(
        test: &str,
        sizes: &[Vec3],
        mods: Vec<Box<dyn Mod>>,
        steps: Vec<Arc<dyn StepType>>,
    ) -> Scene {
        let name = format!("vulcan-scene-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = Folder(folder);
        pick_printer(&folder.0.join("data"));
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

    pub(crate) fn start(
        &mut self,
        command: &str,
        params: &[(&str, Value)],
    ) -> Result<(), CommandError> {
        let params = params
            .iter()
            .map(|(id, value)| (name(id), value.clone()))
            .collect();
        self.engine.run(&cmd(command), &params, None).map(drop)
    }

    /// Runs a command and pumps until its job and all other work have ended.
    pub(crate) fn run(&mut self, command: &str, params: &[(&str, Value)]) {
        self.start(command, params).unwrap();
        self.settle();
    }

    pub(crate) fn settle(&mut self) {
        self.pump_until(|engine| {
            let mut jobs = engine.jobs().iter();
            !jobs.any(|job| job.state == JobState::Running) && engine.is_settled()
        });
    }

    pub(crate) fn pump_until(&mut self, done: impl Fn(&Engine) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.engine.pump();
            if done(&self.engine) {
                return;
            }
            assert!(Instant::now() < deadline, "the work did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(crate) fn all(&self) -> Vec<ObjectId> {
        let kind = KindId::parse(MODEL).unwrap();
        let document = self.engine.session().editor().document();
        document
            .objects_of_kind(&kind)
            .map(|model| model.id())
            .collect()
    }

    /// The last step of `model` of the kind `kind`.
    pub(crate) fn step(&self, model: ObjectId, kind: &str) -> ObjectId {
        let document = self.engine.session().editor().document();
        scene::steps_of(document, model)
            .into_iter()
            .rfind(|&step| document.object(step).unwrap().kind().to_string() == kind)
            .unwrap()
    }
}
