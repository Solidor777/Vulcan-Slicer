// SPDX-License-Identifier: AGPL-3.0-only
//! Helpers the tests of this crate share.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use vulcan_cmd::engine::{Engine, EngineConfig, Ran};
use vulcan_cmd::{JobState, PanelId, Platform};
use vulcan_graph::{KindId, ObjectId, ParamValues, Value, scene};
use vulcan_profile::{Library, photon_p1_max};
use vulcan_task::PoolConfig;

use vulcan_cmd::{CommandDef, CommandId, KeyChord, Mod, Registrar, Registry, RegistryError};
use vulcan_graph::{
    ChoiceOption, ParamDef, ParamGroup, ParamName, ParamSchema, ParamType, QualifiedName,
};

use crate::icons::install_fonts;
use crate::panel_context::{PaneFocus, PanelEffect, PanelEnv};
use crate::{GraphUiMod, NavigationMap, PanelContext, PanelView, Strings};

/// Picks the built-in Anycubic Photon P1 Max as the printer of new projects, for a program that
/// then opens with the data folder `data`.
pub(crate) fn pick_printer(data: &Path) {
    let name = photon_p1_max().name;
    let mut library = Library::open(&data.join("profiles"));
    library.pick_machine(&name).unwrap();
}

/// The boxes of a cup of 30 mm, closed on the plate side and open towards the film.
pub(crate) const CUP: [[[f32; 3]; 2]; 5] = [
    [[0.0, 0.0, 0.0], [30.0, 30.0, 2.0]],
    [[0.0, 0.0, 1.0], [2.0, 30.0, 10.0]],
    [[28.0, 0.0, 1.0], [30.0, 30.0, 10.0]],
    [[1.0, 0.0, 1.0], [29.0, 2.0, 10.0]],
    [[1.0, 28.0, 1.0], [29.0, 30.0, 10.0]],
];

/// Strings over a registry with no mods.
pub(crate) fn strings() -> Strings {
    let registry = Registry::from_mods([]).expect("an empty registry builds");
    Strings::new(Arc::new(registry))
}

/// A scratch folder that moves itself to the recycle bin when it is dropped.
pub(crate) struct ScratchDir(PathBuf);

impl std::ops::Deref for ScratchDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_cmd::recycle(&self.0) {
            tracing::warn!(path = %self.0.display(), %error, "a scratch folder stays");
        }
    }
}

/// A fresh, empty folder under the workspace's `temp` folder, for a test that writes files.
pub(crate) fn scratch_dir() -> ScratchDir {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let temp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = temp.join(format!("vulcan-ui-{}-{n}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    ScratchDir(dir)
}

/// A mod in namespace `say` with one command, `say.word`, bound to `Mod+S`, that chooses between
/// the options `loud` and `soft`.
pub(crate) struct Say;

impl Mod for Say {
    fn namespace(&self) -> &str {
        "say"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let option = |id: &str, label: &str| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        };
        let params = ParamSchema::new(vec![ParamDef {
            name: ParamName::new("how").unwrap(),
            help: String::new(),
            label: "How".to_owned(),
            ty: ParamType::Choice {
                options: vec![option("loud", "Loudly"), option("soft", "Softly")],
            },
            default: None,
        }])
        .and_then(|schema| {
            schema.with_groups(vec![ParamGroup {
                id: QualifiedName::parse("say.how").unwrap(),
                label: "How".to_owned(),
                params: vec![ParamName::new("how").unwrap()],
            }])
        })
        .unwrap();
        let id = CommandId::parse("say.word").unwrap();
        let command = CommandDef::new(id, "Say", |_context, _params| Ok(()))
            .with_shortcut(KeyChord::parse("Mod+S").unwrap());
        registrar.command(command.with_params(params))
    }
}

/// The registry of the mod `Say`.
pub(crate) fn say_registry() -> Arc<Registry> {
    Arc::new(Registry::from_mods([&Say as &dyn Mod]).expect("the registry builds"))
}

/// What the harness of a [`PanelBench`] keeps between frames.
pub(crate) struct BenchState {
    /// Taken only to close it when the bench is dropped.
    engine: Option<Engine>,
    strings: Strings,
    view: Box<dyn PanelView>,
    fonts_installed: bool,
    /// The graphics device a panel draws with; none unless a test sets one.
    pub(crate) gpu: Option<eframe::egui_wgpu::RenderState>,
}

impl BenchState {
    pub(crate) fn engine_mut(&mut self) -> &mut Engine {
        self.engine.as_mut().expect("the engine is open")
    }

    /// Draws the panel and applies what it asks for, as the window does.
    fn frame(&mut self, ui: &mut egui::Ui) {
        // Fonts set in a frame are usable from the next one.
        if !std::mem::replace(&mut self.fonts_installed, true) {
            install_fonts(ui.ctx());
            ui.ctx().request_repaint();
            return;
        }
        let navigation = NavigationMap::default();
        let toggles = BTreeMap::new();
        let engine = self.engine.as_mut().expect("the engine is open");
        let env = PanelEnv {
            engine,
            strings: &self.strings,
            navigation: &navigation,
            toggles: &toggles,
            graph: &GraphUiMod::default(),
            platform: Platform::current(),
            gpu: self.gpu.as_ref(),
            keys_blocked: false,
            recent: &[],
        };
        let panel = PanelId::parse("bench.panel").unwrap();
        let mut effects = Vec::new();
        let mut cx = PanelContext::new(env, &panel, PaneFocus::default(), &mut effects);
        self.view.ui(ui, &mut cx);
        for effect in effects {
            match effect {
                PanelEffect::Run {
                    command,
                    params,
                    gesture,
                } => {
                    self.engine_mut().run(&command, &params, gesture).unwrap();
                }
                PanelEffect::Invoke(command, given) => {
                    self.engine_mut().run(&command, &given, None).unwrap();
                }
                PanelEffect::CancelGesture(gesture) => {
                    self.engine_mut().cancel_gesture(gesture);
                }
                PanelEffect::CancelJob(id) => {
                    self.engine_mut().cancel_job(id);
                }
                PanelEffect::AskGhost(model, ask) => self.engine_mut().ask_ghost(model, ask),
                PanelEffect::AskHole(model, ask) => self.engine_mut().ask_hole(model, ask),
                PanelEffect::AskSkin(model) => {
                    self.engine_mut().skinned(model);
                }
                // A bench holds one panel and no dock.
                PanelEffect::Reveal(..) => {}
                PanelEffect::WantBody(plate, wanted) => {
                    self.engine_mut().want_body(plate, wanted);
                }
                PanelEffect::LookNear(plate, offsets) => {
                    self.engine_mut().look_near(plate, &offsets);
                }
            }
        }
        self.engine_mut().pump();
    }
}

/// One panel over an engine of its own, in a test window.
pub(crate) struct PanelBench {
    // The harness holds the engine, so it is dropped before the folder the engine writes in.
    pub(crate) harness: Harness<'static, BenchState>,
    folder: ScratchDir,
}

impl PanelBench {
    pub(crate) fn new(view: Box<dyn PanelView>) -> PanelBench {
        PanelBench::with_mods(view, Vec::new())
    }

    /// A bench whose engine also has the commands of `mods`.
    pub(crate) fn with_mods(view: Box<dyn PanelView>, mods: Vec<Box<dyn Mod>>) -> PanelBench {
        let folder = scratch_dir();
        pick_printer(&folder.join("data"));
        PanelBench::open(folder, view, mods)
    }

    /// A bench whose projects have no printer chosen.
    pub(crate) fn without_printer(view: Box<dyn PanelView>) -> PanelBench {
        PanelBench::open(scratch_dir(), view, Vec::new())
    }

    fn open(folder: ScratchDir, view: Box<dyn PanelView>, mods: Vec<Box<dyn Mod>>) -> PanelBench {
        let engine = Engine::new(EngineConfig {
            data: folder.join("data"),
            pool: PoolConfig {
                workers: 2,
                screen_workers: 0,
            },
            memory_limit_bytes: None,
            mods,
            steps: Vec::new(),
            pictures: None,
        })
        .unwrap();
        let strings = Strings::new(Arc::clone(engine.session().registry()));
        let state = BenchState {
            engine: Some(engine),
            strings,
            view,
            fonts_installed: false,
            gpu: None,
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 700.0))
            .build_ui_state(|ui, state: &mut BenchState| state.frame(ui), state);
        harness.run();
        PanelBench { harness, folder }
    }

    pub(crate) fn engine(&self) -> &Engine {
        let engine = self.harness.state().engine.as_ref();
        engine.expect("the engine is open")
    }

    /// Runs a command with the given settings and draws the result.
    pub(crate) fn run(&mut self, command: &str, settings: &[(&str, Value)]) -> Ran {
        let settings: ParamValues = settings
            .iter()
            .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
            .collect();
        let id = CommandId::parse(command).unwrap();
        let ran = self
            .harness
            .state_mut()
            .engine_mut()
            .run(&id, &settings, None);
        self.draw();
        ran.unwrap()
    }

    /// Imports a tetrahedron and returns its model.
    pub(crate) fn import(&mut self) -> ObjectId {
        let corners = [[0, 0, 0], [10, 0, 0], [0, 10, 0], [0, 0, 10]];
        let mut text = String::from("solid t\n");
        for triangle in [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
            text.push_str("facet normal 0 0 0\nouter loop\n");
            for [x, y, z] in triangle.map(|corner: usize| corners[corner]) {
                text.push_str(&format!("vertex {x} {y} {z}\n"));
            }
            text.push_str("endloop\nendfacet\n");
        }
        text.push_str("endsolid t\n");
        self.import_text("solid.stl", text)
    }

    /// Imports the ASCII STL `text` as the file `name` and returns its model.
    fn import_text(&mut self, name: &str, text: String) -> ObjectId {
        let path = self.folder.join(name);
        std::fs::write(&path, text).unwrap();
        let paths = Value::List(vec![Value::Path(path)]);
        let Ran::Job(id) = self.run("file.import", &[("paths", paths)]) else {
            panic!("an import is a job");
        };
        self.wait_until("the import ends", |engine| {
            !engine
                .jobs()
                .iter()
                .any(|job| job.id == id && job.state == JobState::Running)
        });
        self.wait_for_steps();
        self.engine().session().selection().primary().unwrap()
    }

    /// Imports the boxes, each from its lowest corner to its highest, as one model.
    pub(crate) fn import_boxes(&mut self, boxes: &[[[f32; 3]; 2]]) -> ObjectId {
        const FACES: [[usize; 4]; 6] = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let mut text = String::from("solid b\n");
        for [low, high] in boxes {
            let corner = |index: usize| {
                [0, 1, 2].map(|axis| {
                    let from = if index >> axis & 1 == 0 { low } else { high };
                    from[axis]
                })
            };
            for [a, b, c, d] in FACES {
                for triangle in [[a, b, c], [a, c, d]] {
                    text.push_str("facet normal 0 0 0\nouter loop\n");
                    for [x, y, z] in triangle.map(corner) {
                        text.push_str(&format!("vertex {x} {y} {z}\n"));
                    }
                    text.push_str("endloop\nendfacet\n");
                }
            }
        }
        text.push_str("endsolid b\n");
        self.import_text("boxes.stl", text)
    }

    /// Gives the plate a resin of its own, whose layers are 0.05 mm.
    pub(crate) fn pick_resin(&mut self) {
        let text = |text: &str| Value::Text(text.to_owned());
        let resin = [
            ("kind", Value::Choice("resin".to_owned())),
            ("name", text("My grey")),
        ];
        self.run("profile.new", &resin);
        let plate = Value::Ref(Some(self.first_of(scene::PLATE)));
        let chosen = [("plate", plate), ("name", text("My grey"))];
        self.run("plate.set_resin", &chosen);
        let step = Value::Ref(Some(self.first_of(scene::SLICE)));
        let height = [
            ("step", step),
            ("name", text("layer_height")),
            ("value", Value::mm(0.05)),
        ];
        self.run("step.set", &height);
    }

    /// The first object of the kind `kind` in the project.
    pub(crate) fn first_of(&self, kind: &str) -> ObjectId {
        let kind = KindId::parse(kind).unwrap();
        let document = self.engine().session().editor().document();
        document.objects_of_kind(&kind).next().unwrap().id()
    }

    /// Waits until every step has its result, and draws it.
    pub(crate) fn wait_for_steps(&mut self) {
        self.wait_until("the steps are worked out", Engine::is_settled);
    }

    /// Draws until nothing moves, or a few frames when a step at work keeps its spinner turning.
    pub(crate) fn draw(&mut self) {
        self.harness.run_ok();
    }

    /// Pumps the engine until `done`, which `what` names, and draws the result.
    pub(crate) fn wait_until(&mut self, what: &str, done: impl Fn(&Engine) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.harness.state_mut().engine_mut().pump();
            if done(self.engine()) {
                break;
            }
            assert!(Instant::now() < deadline, "waited too long until {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.draw();
    }
}

impl Drop for PanelBench {
    /// Closes the engine, which lets go of the files in the folder before it is recycled.
    fn drop(&mut self) {
        if let Some(engine) = self.harness.state_mut().engine.take()
            && let Err(error) = engine.close()
        {
            tracing::warn!(%error, "closing the engine of a test failed");
        }
    }
}
