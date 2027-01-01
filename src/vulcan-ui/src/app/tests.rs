// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the window: closing, simulated input and remote control.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use glam::DVec3;
use vulcan_cmd::control::{
    ControlAnswer, ControlInfo, ControlReply, ControlRequest, KeysAction, WaitUntil,
};
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{JobState, KeyChord};
use vulcan_graph::project::value_to_json;
use vulcan_graph::scene::{EDIT_SUPPORTS, steps_of};
use vulcan_graph::{ObjectId, ParamDef, ParamType, Value, scene};
use vulcan_profile::{Kind, Profile, fields};
use vulcan_task::Queue;

use super::*;
use crate::FileKind;
use crate::fixtures::{ScratchDir, pick_printer, scratch_dir, strings};
use crate::profiles::OpenProfiles;
use crate::properties::slice_step;

/// A remote server that only counts its starts.
struct Counting(Arc<AtomicUsize>);

impl RemoteServer for Counting {
    fn new_key(&self) -> Result<String, RemoteServerError> {
        Ok("key".to_owned())
    }

    fn start(
        &mut self,
        _key: &str,
        _calls: ControlHandle,
    ) -> Result<SocketAddr, RemoteServerError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(SocketAddr::from(([127, 0, 0, 1], 47640)))
    }

    fn stop(&mut self) {}

    fn last_call(&self) -> Option<Instant> {
        None
    }
}

/// A window over an engine of its own, in a test window.
struct Window {
    harness: Harness<'static, Option<ShellApp>>,
    folder: ScratchDir,
}

/// What a save picker was opened with: the endings it offers and the name it starts with.
type Asked = Arc<Mutex<Vec<(Vec<String>, String)>>>;

/// File pickers that note what a save picker is asked and are then cancelled.
struct Cancelled(Asked);

impl FileDialogs for Cancelled {
    fn pick_open(&self, _title: &str, _kinds: &[FileKind]) -> PendingPick {
        PendingPick::answered(None)
    }

    fn pick_open_many(
        &self,
        _title: &str,
        _kinds: &[FileKind],
    ) -> PendingPick<Vec<std::path::PathBuf>> {
        PendingPick::answered(None)
    }

    fn pick_save(&self, _title: &str, kinds: &[FileKind], suggested_name: &str) -> PendingPick {
        let endings = kinds.iter().flat_map(|kind| kind.extensions.clone());
        let asked = (endings.collect(), suggested_name.to_owned());
        self.0.lock().unwrap().push(asked);
        PendingPick::answered(None)
    }
}

impl Window {
    fn new(server: Option<Box<dyn RemoteServer>>) -> Window {
        let folder = scratch_dir();
        pick_printer(&folder.join("data"));
        Window::over(folder, server)
    }

    /// A window over an engine whose folders lie in `folder`.
    fn over(folder: ScratchDir, server: Option<Box<dyn RemoteServer>>) -> Window {
        let dirs = AppDirs {
            config: folder.join("config"),
            data: folder.join("data"),
        };
        let mut config = ShellConfig::new(dirs);
        if let Some(server) = server {
            config = config.with_remote_server(server);
        }
        let app = ShellApp::new(config).unwrap();
        let harness = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_ui_state(
                |ui, app: &mut Option<ShellApp>| {
                    let app = app.as_mut().expect("the window is open");
                    app.logic(ui.ctx());
                    app.frame(ui);
                },
                Some(app),
            );
        let mut window = Window { harness, folder };
        window.frames();
        window
    }

    /// Closes the program and starts it again over the same folders.
    fn restart(&mut self, server: Option<Box<dyn RemoteServer>>) {
        if let Some(app) = self.harness.state_mut().take() {
            app.close();
        }
        let dirs = AppDirs {
            config: self.folder.join("config"),
            data: self.folder.join("data"),
        };
        let mut config = ShellConfig::new(dirs);
        if let Some(server) = server {
            config = config.with_remote_server(server);
        }
        let app = ShellApp::new(config).unwrap();
        *self.harness.state_mut() = Some(app);
        self.frames();
    }

    fn app(&mut self) -> &mut ShellApp {
        self.harness
            .state_mut()
            .as_mut()
            .expect("the window is open")
    }

    fn frames(&mut self) {
        for _ in 0..4 {
            self.harness.step();
        }
    }

    /// Runs what the toolkit runs while the window is minimized: the logic alone, with no pass.
    /// `events` are what happened to the window. Returns what the window was asked to do.
    fn run_minimized(&mut self, events: &[egui::ViewportEvent]) -> Vec<egui::ViewportCommand> {
        let mut input = self.harness.input_mut().clone();
        let viewport = input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .expect("the window has a viewport");
        viewport.minimized = Some(true);
        viewport.events = events.to_vec();
        let ctx = self.harness.ctx.clone();
        let output = ctx.run_logic(&input, |ctx| self.app().logic(ctx));
        output.viewport_commands.into_values().flatten().collect()
    }

    /// Sends `request` to a minimized window and runs its logic until the answer comes, checking
    /// that the window is left minimized.
    fn call_minimized(&mut self, request: ControlRequest) -> ControlAnswer {
        let answer = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&answer);
        self.app()
            .control()
            .send(request, move |reply| *kept.lock().unwrap() = Some(reply));
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            let asked = self.run_minimized(&[]);
            assert!(!asked.contains(&egui::ViewportCommand::Minimized(false)));
            if let Some(reply) = answer.lock().unwrap().take() {
                return reply.expect("the call is not refused");
            }
            assert!(Instant::now() < deadline, "the call was not answered");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Writes a tetrahedron to the test's folder and returns its path.
    fn solid(&self) -> std::path::PathBuf {
        let path = self.folder.join("solid.stl");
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
        std::fs::write(&path, text).unwrap();
        path
    }

    /// Draws frames until no job runs.
    fn finish_jobs(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.harness.step();
            let jobs = self.app().core.engine.jobs();
            if !jobs.iter().any(|job| job.state == JobState::Running) {
                break;
            }
            assert!(Instant::now() < deadline, "the job did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frames();
    }

    /// Imports a tetrahedron, which leaves the project with unsaved changes.
    fn change_project(&mut self) {
        let path = self.solid();
        self.app().import(vec![path]);
        self.frames();
        self.harness.key_press(egui::Key::Enter);
        self.finish_jobs();
        assert!(self.app().session().editor().is_modified());
    }

    /// Closes the program, leaves behind a crashed run whose project holds one model, spoils its
    /// recovery copy when asked to, and starts the window again.
    fn restart_after_a_crash(&mut self, spoil: bool) {
        if let Some(app) = self.harness.state_mut().take() {
            app.close();
        }
        let data = self.folder.join("data");
        let mut engine = Engine::new(EngineConfig {
            data: data.clone(),
            pool: PoolConfig::default(),
            memory_limit_bytes: None,
            mods: Vec::new(),
            steps: Vec::new(),
            pictures: None,
        })
        .unwrap();
        let name = ParamName::new("paths").unwrap();
        let paths = Value::List(vec![Value::Path(self.solid())]);
        let command = CommandId::parse(CMD_IMPORT).unwrap();
        engine
            .run(&command, &ParamValues::from([(name, paths)]), None)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(300);
        while engine.session().editor().history().undo_len() == 0 {
            engine.pump();
            assert!(Instant::now() < deadline, "the import did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(engine.close_keeping_changes().unwrap());
        if spoil {
            for slot in std::fs::read_dir(data.join("recovery")).unwrap() {
                let slot = slot.unwrap().path();
                for copy in ["a", "b"] {
                    let Ok(files) = std::fs::read_dir(slot.join(copy)) else {
                        continue;
                    };
                    for file in files {
                        std::fs::write(file.unwrap().path(), "spoilt").unwrap();
                    }
                }
            }
        }
        self.restart(None);
    }

    fn click(&mut self, button: &str) {
        self.harness.get_by_label(button).click();
        self.frames();
    }

    fn models(&mut self) -> usize {
        let kind = vulcan_graph::KindId::parse(scene::MODEL).unwrap();
        let document = self.app().session().editor().document();
        document.objects_of_kind(&kind).count()
    }

    /// Asks the window to close, as its close button does, and returns whether it was held open.
    fn close(&mut self) -> bool {
        let viewport = self
            .harness
            .input_mut()
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .expect("the window has a viewport");
        viewport.events.push(egui::ViewportEvent::Close);
        self.harness.step();
        let output = self.harness.output().viewport_output.values();
        let held = output
            .flat_map(|viewport| &viewport.commands)
            .any(|command| *command == egui::ViewportCommand::CancelClose);
        let viewport = self
            .harness
            .input_mut()
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .expect("the window has a viewport");
        viewport.events.clear();
        self.frames();
        held
    }

    /// Sends `request` as a program outside the window does and waits for the answer.
    fn call(&mut self, request: ControlRequest) -> ControlReply {
        let answer = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&answer);
        self.app()
            .control()
            .send(request, move |reply| *kept.lock().unwrap() = Some(reply));
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.harness.step();
            if let Some(reply) = answer.lock().unwrap().take() {
                return reply;
            }
            assert!(Instant::now() < deadline, "the call was not answered");
        }
    }
}

impl Drop for Window {
    /// Closes the engine, which lets go of the files in the folder before it is recycled.
    fn drop(&mut self) {
        if let Some(app) = self.harness.state_mut().take() {
            app.close();
        }
    }
}

#[test]
fn a_model_without_a_unit_asks_once() {
    let mut window = Window::new(None);
    let first = window.solid();
    let second = window.folder.join("second.stl");
    std::fs::copy(&first, &second).unwrap();

    window.app().import(vec![first, second]);
    window.frames();
    window.harness.get_by_label("Unit of 2 files");
    window.harness.key_press(egui::Key::Enter);
    window.finish_jobs();

    assert!(window.harness.query_by_label("Unit of 2 files").is_none());
    assert_eq!(window.app().core.engine.jobs().iter().count(), 1);
    let engine = &window.app().core.engine;
    let kind = vulcan_graph::KindId::parse(scene::MODEL).unwrap();
    let models = engine.session().editor().document().objects_of_kind(&kind);
    let widths: Vec<f32> = models
        .map(|model| {
            let drawn = engine.evaluator().drawn(model.id()).unwrap();
            drawn.bodies.bodies[0].mesh.bounds().unwrap().size().x as f32
        })
        .collect();
    assert_eq!(widths, [10.0, 10.0]);
}

#[test]
fn enter_imports_after_the_layer_slider_was_used() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    window.show("preview");
    window.finish_jobs();
    window.wait_for_label("Layer knob");
    let knob = window.harness.get_by_label("Layer knob").rect().center();
    window.harness.drag_at(knob);
    window.harness.step();
    window.harness.drop_at(knob);
    window.frames();
    assert!(
        window
            .harness
            .ctx
            .memory(|memory| memory.focused().is_some())
    );
    let path = window.solid();
    window.app().take_files(vec![path]);
    window.frames();
    let layer = window.app().session().view_state().layer;

    window.harness.key_press(egui::Key::ArrowUp);
    window.frames();
    assert_eq!(window.app().session().view_state().layer, layer);

    window.harness.key_press(egui::Key::Enter);
    window.finish_jobs();
    assert_eq!(window.models(), 2);
}

#[test]
fn files_that_join_the_question_keep_the_chosen_unit() {
    let mut window = Window::new(None);
    let first = window.solid();
    let second = window.folder.join("second.stl");
    std::fs::copy(&first, &second).unwrap();
    window.app().take_files(vec![first]);
    window.frames();
    window.harness.get_by_label("Inches").click();
    window.frames();

    window.app().take_files(vec![second]);
    window.frames();

    let ask = window
        .app()
        .unit_ask
        .as_ref()
        .expect("the question is open");
    assert_eq!((ask.paths.len(), ask.unit), (2, "inch"));
}

#[test]
fn an_import_is_framed() {
    let mut window = Window::new(None);
    window.change_project();

    let session = window.app().session();
    let plate = session
        .editor()
        .document()
        .objects()
        .find_map(|object| match object.value(&built_in_name("size")) {
            Some(Value::Point3(size)) => Some(*size),
            _ => None,
        })
        .expect("the plate has a size");
    let view = session.view_state();
    // The 10 mm solid stands in the middle of the plate.
    let middle = (plate / 2.0).with_z(5.0);
    let target = view.cameras[&view.active].target;
    assert!(target.distance(middle) < 1e-3, "{target} {middle}");
    assert!(window.app().framing.is_empty());
}

#[test]
fn outside_control_is_off_until_turned_on() {
    let starts = Arc::new(AtomicUsize::new(0));
    let mut window = Window::new(Some(Box::new(Counting(Arc::clone(&starts)))));
    assert!(!window.app().preferences().remote.on);
    assert_eq!(starts.load(Ordering::SeqCst), 0);

    let ctx = window.harness.ctx.clone();
    window
        .app()
        .apply_preference(&ctx, PrefsChange::RemoteOn(true));
    window.frames();
    assert!(window.app().preferences().remote.on);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    window
        .harness
        .get_by_label("Outside control on at 127.0.0.1:47640");
}

#[test]
fn outside_control_that_was_turned_on_starts_again_with_the_program() {
    let starts = Arc::new(AtomicUsize::new(0));
    let server = || Box::new(Counting(Arc::clone(&starts)));
    let mut window = Window::new(Some(server()));
    window.app().invoke(&shell_mod::command_id("app.settings"));
    window.frames();
    window.harness.get_by_label("Outside control").click();
    window.frames();
    window.harness.get_by_label("Allow outside control").click();
    window.frames();

    window.restart(Some(server()));

    assert!(window.app().preferences().remote.on);
    assert_eq!(starts.load(Ordering::SeqCst), 2);
}

#[test]
fn quit_and_clear_history_ask_first() {
    let mut window = Window::new(None);
    window.change_project();
    let entries = |window: &mut Window| window.app().session().editor().history().undo_len();
    let before = entries(&mut window);

    window.app().invoke(&shell_mod::command_id("history.clear"));
    window.frames();
    window.harness.get_by_label("Cancel").click();
    window.frames();
    assert_eq!(entries(&mut window), before);

    window.app().invoke(&shell_mod::command_id("app.quit"));
    window.harness.step();
    let output = window.harness.output().viewport_output.values();
    let mut commands = output.flat_map(|viewport| &viewport.commands);
    assert!(commands.any(|command| *command == egui::ViewportCommand::Close));
}

#[test]
fn settings_open_inside_a_small_window() {
    let mut window = Window::new(None);
    window.harness.set_size(egui::vec2(1280.0, 720.0));
    window.frames();
    window.app().invoke(&shell_mod::command_id("app.settings"));
    window.frames();

    let id = egui::Id::unique(crate::prefs_window::WINDOW_ID);
    let shown = window.harness.ctx.memory(|memory| memory.area_rect(id));
    let shown = shown.expect("the Settings window is open");
    let screen = window.harness.ctx.content_rect();
    assert!(screen.shrink(1.0).contains_rect(shown), "{shown:?}");
    let off = shown.center() - screen.center();
    assert!(off.length() < 20.0, "{shown:?}");

    // The Keys page offers a key for each tool.
    window.harness.get_by_label("Shortcuts").click();
    window.frames();
    window.harness.get_by_label("Tool: Move");
}

#[test]
fn subtract_with_two_models_chosen_runs_at_once() {
    let mut window = Window::new(None);
    window.change_project();
    let (first, _) = window.chain();
    window.change_project();
    let (last, _) = window.chain();
    let both = Value::RefList(vec![first, last]);
    window.run("select.set", &[("objects", both)]);

    for entry in ["Object", "Combine", "Subtract"] {
        window.harness.get_by_label(entry).click();
        window.frames();
    }

    // The model chosen last is kept, and the other cuts it.
    let document = window.app().session().editor().document();
    let step = *scene::steps_of(document, last).last().unwrap();
    let with = ParamName::new("with").unwrap();
    let with = document.object(step).unwrap().value(&with);
    assert_eq!(with, Some(&Value::Ref(Some(first))));
}

#[test]
fn scale_and_add_step_ask_before_they_run() {
    let mut window = Window::new(None);
    window.change_project();
    for command in ["object.scale", "step.add"] {
        window.app().prompt = None;
        window.app().invoke(&shell_mod::command_id(command));
        window.frames();
        assert!(window.app().prompt.is_some(), "{command}");
    }
}

#[test]
fn a_right_click_on_an_object_offers_delete() {
    let mut window = Window::new(None);
    window.change_project();
    window.harness.get_by_label("solid").click_secondary();
    window.frames();
    window.harness.get_by_label_contains("Delete");
}

#[test]
fn closing_an_unchanged_project_is_not_held() {
    let mut window = Window::new(None);
    assert!(!window.close());
}

#[test]
fn closing_a_changed_project_asks_and_cancel_keeps_it_open() {
    let mut window = Window::new(None);
    window.change_project();
    assert!(window.close());
    window.harness.get_by_label("Cancel").click();
    window.frames();
    assert!(window.harness.query_by_label("Don't save").is_none());
    assert!(!window.app().should_close());
}

#[test]
fn dont_save_closes_the_window() {
    let mut window = Window::new(None);
    window.change_project();
    assert!(window.close());
    window.harness.get_by_label("Don't save").click();
    window.frames();
    assert!(window.app().should_close());
}

#[test]
fn simulated_keys_open_the_command_palette_and_controls_are_listed() {
    let mut window = Window::new(None);
    let chord = KeyChord::parse("Mod+K").unwrap();
    let keys = ControlRequest::Keys(KeysAction::Press(chord));
    assert_eq!(window.call(keys), Ok(ControlAnswer::Done));
    window.frames();
    assert!(window.app().palette.is_some());

    let Ok(ControlAnswer::Controls(controls)) = window.call(ControlRequest::ListControls) else {
        panic!("the controls are listed");
    };
    assert!(controls.iter().any(|control| control.name == "Objects"));
}

#[test]
fn a_tool_is_turned_on_from_outside() {
    let mut window = Window::new(None);
    let Ok(ControlAnswer::Tools(tools)) = window.call(ControlRequest::ListTools) else {
        panic!("the tools are listed");
    };
    let other = tools.iter().find(|tool| !tool.on).expect("a tool is off");
    let request = ControlRequest::SetTool {
        tool: other.id.clone(),
        on: true,
        options: ParamValues::new(),
    };
    assert!(window.call(request).is_ok());
    assert_eq!(window.app().tool(), other.id);
}

#[test]
fn a_changed_shortcut_works_after_a_restart() {
    let mut window = Window::new(None);
    let chord = KeyChord::parse("Mod+J").unwrap();
    let find = Action::Command(CommandId::parse("app.find").unwrap());
    let ctx = window.harness.ctx.clone();
    // What the settings page reports when the user binds the chord.
    let bind = PrefsChange::Bind {
        chord,
        action: find,
    };
    window.app().apply_preference(&ctx, bind);
    let app = window.app();
    save_settings(&app.preferences_file, prefs::to_json(app.preferences()));

    window.restart(None);
    let keys = ControlRequest::Keys(KeysAction::Press(chord));
    assert_eq!(window.call(keys), Ok(ControlAnswer::Done));
    window.frames();
    assert!(window.app().palette.is_some());
}

impl Window {
    /// Runs a command on the engine, with the settings named, and draws the result.
    fn run(&mut self, command: &str, settings: &[(&str, Value)]) {
        let settings: ParamValues = settings
            .iter()
            .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
            .collect();
        let id = CommandId::parse(command).unwrap();
        self.app().core.engine.run(&id, &settings, None).unwrap();
        self.frames();
    }

    /// The model selected last and its chain of steps.
    fn chain(&mut self) -> (ObjectId, Vec<ObjectId>) {
        let session = self.app().session();
        let model = session.selection().primary().expect("a model is selected");
        (model, scene::steps_of(session.editor().document(), model))
    }
}

/// Draws frames until the graph shows the node `name`: a worker finds the places of the nodes.
fn wait_for_node(window: &mut Window, name: &str) {
    let deadline = Instant::now() + Duration::from_secs(300);
    let named = |window: &Window| {
        let harness = &window.harness;
        harness
            .query_by_role_and_label(egui::Role::Button, name)
            .is_some()
    };
    while !named(window) {
        assert!(Instant::now() < deadline, "{name} is not drawn");
        std::thread::sleep(Duration::from_millis(5));
        window.harness.step();
    }
}

/// The graph node, or the list row, named `name`.
fn node<'a>(window: &'a Window, name: &'a str) -> egui_kittest::Node<'a> {
    window
        .harness
        .get_by_role_and_label(egui::Role::Button, name)
}

#[test]
fn a_right_click_delete_removes_the_model_not_the_step_selected_after_it() {
    let mut window = Window::new(None);
    window.change_project();
    let (model, chain) = window.chain();
    let settings = [
        ("objects", Value::RefList(vec![model])),
        ("step", Value::Ref(Some(chain[1]))),
    ];
    window.run("select.set", &settings);

    // The name in Objects, which comes before the Settings panel's name field.
    node(&window, "solid").click_secondary();
    window.frames();
    window.harness.get_by_label_contains("Delete").click();
    window.frames();
    let document = window.app().session().editor().document();
    assert!(document.object(model).is_none());
}

#[test]
fn a_right_click_among_marked_nodes_acts_on_that_node_and_deletes_every_marked_one() {
    let mut window = Window::new(None);
    window.change_project();
    let kind = Value::Text("step.place".to_owned());
    window.run("step.add", &[("kind", kind)]);
    let (_, chain) = window.chain();
    for (step, name) in [(chain[1], "first"), (chain[2], "second")] {
        let settings = [
            ("step", Value::Ref(Some(step))),
            ("name", Value::Text(name.to_owned())),
        ];
        window.run("step.rename", &settings);
    }
    window.show_graph();
    // The lists that name the models and steps too are closed, so a name means a node.
    window.edit("layout.toggle_objects", &[]);
    window.edit("layout.toggle_steps", &[]);
    wait_for_node(&mut window, "solid");
    node(&window, "solid").click_secondary();
    window.frames();
    window.harness.get_by_label("Open").click();
    window.frames();
    wait_for_node(&mut window, "first");

    node(&window, "first").click();
    window.frames();
    node(&window, "second").click_modifiers(egui::Modifiers::SHIFT);
    window.frames();
    assert_eq!(window.app().session().selected_step(), Some(chain[2]));
    node(&window, "first").click_secondary();
    window.frames();
    assert_eq!(window.app().session().selected_step(), Some(chain[1]));

    let entries = window.app().session().editor().history().undo_len();
    window.harness.get_by_label_contains("Delete").click();
    window.frames();
    assert_eq!(window.chain().1, chain[..1]);
    let after = window.app().session().editor().history().undo_len();
    assert_eq!(after, entries + 1);
}

#[test]
fn the_status_bar_says_what_a_click_does_with_a_fin() {
    let mut window = Window::new(None);
    window.change_project();
    let support = Value::Choice("support".to_owned());
    window.run("workspace.show", &[("workspace", support)]);
    let add = Value::Choice("add".to_owned());
    window.run("view.support_tool", &[("tool", add)]);
    window
        .harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Shape")
        .click();
    window.frames();
    window.harness.get_by_label("Fin").click();
    window.frames();

    // The bar of the tool and the status bar.
    let said = window
        .harness
        .query_all_by_label("Click where the fin begins");
    assert_eq!(said.count(), 2);
}

#[test]
fn enter_in_the_set_colour_prompt_accepts_the_colour_shown() {
    let mut window = Window::new(None);
    window.change_project();
    let (model, _) = window.chain();
    let red = Value::Text("#aa3322".to_owned());
    let settings = [
        ("objects", Value::RefList(vec![model])),
        ("colour", red.clone()),
    ];
    window.run("object.set_colour", &settings);
    window
        .app()
        .invoke(&shell_mod::command_id("object.set_colour"));
    window.frames();
    window.harness.key_press(egui::Key::Enter);
    window.frames();
    assert!(window.app().prompt.is_none());
    let document = window.app().session().editor().document();
    let name = ParamName::new("colour").unwrap();
    assert_eq!(document.object(model).unwrap().value(&name), Some(&red));
}

#[test]
fn edits_made_while_another_project_is_read_are_asked_about() {
    let mut window = Window::new(None);
    let other = window.folder.join("other.vulcan");
    let save = [("path", Value::Path(other.clone()))];
    window.run("file.save_as", &save);
    window.finish_jobs();
    window.change_project();
    let (model, _) = window.chain();
    window.app().apply(open_recent_effect(&other));
    window.frames();

    window.harness.get_by_label("Don't save").click();
    window.harness.step();
    // The other project is read, and nothing has taken it in yet.
    let red = ParamValues::from([
        (
            ParamName::new("objects").unwrap(),
            Value::RefList(vec![model]),
        ),
        (
            ParamName::new("colour").unwrap(),
            Value::Text("#aa3322".to_owned()),
        ),
    ]);
    let colour = CommandId::parse("object.set_colour").unwrap();
    window.app().core.engine.run(&colour, &red, None).unwrap();
    window.finish_jobs();

    assert_eq!(window.models(), 1);
    window.click("Don't save");
    window.finish_jobs();
    assert_eq!(window.models(), 0);
}

#[test]
fn recover_asks_about_the_open_changes_and_cancel_keeps_the_offer() {
    let mut window = Window::new(None);
    window.restart_after_a_crash(false);
    window.change_project();
    window.change_project();

    window.click("Recover");
    window.click("Cancel");
    assert_eq!(window.models(), 2);

    window.click("Recover");
    window.click("Don't save");
    window.finish_jobs();
    assert_eq!(window.models(), 1);
    assert!(window.harness.query_by_label("Recover").is_none());
}

#[test]
fn a_recovery_that_fails_leaves_the_offer() {
    let mut window = Window::new(None);
    window.restart_after_a_crash(true);

    window.click("Recover");
    window.finish_jobs();

    assert_eq!(window.models(), 0);
    window.harness.get_by_label("Recover");
}

#[test]
fn a_run_discarded_from_outside_is_offered_no_more() {
    let mut window = Window::new(None);
    window.restart_after_a_crash(false);
    let run = window.app().core.engine.crashed()[0].id.clone();

    window.run("file.discard_recovery", &[("run", Value::Text(run))]);

    assert!(window.harness.query_by_label("Recover").is_none());
}

impl Window {
    /// Runs a command on the window's engine and draws the result.
    fn edit(&mut self, command: &str, settings: &[(&str, Value)]) {
        let id = CommandId::parse(command).unwrap();
        let settings: ParamValues = settings
            .iter()
            .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
            .collect();
        let engine = &mut self.app().core.engine;
        engine.run(&id, &settings, None).unwrap();
        self.frames();
    }

    /// Imports a tetrahedron 10 mm high and gives the plate a screen of 200 x 200 pixels and a
    /// resin with layers of 0.1 mm and every value a print file needs.
    fn ready_to_slice(&mut self) {
        self.change_project();
        let (plate, step) = slice_step(self.app().session().editor().document()).unwrap();
        let document = self.app().session().editor().document();
        let held = document.object(plate).unwrap();
        let Some(Value::Text(machine)) = held.value(&ParamName::new("machine").unwrap()) else {
            panic!("the plate has no machine");
        };
        let mut machine = Profile::from_text(machine).unwrap();
        for pixels in ["pixels_x", "pixels_y"] {
            let pixels = ParamName::new(pixels).unwrap();
            machine.set(&pixels, Value::Int(200)).unwrap();
        }
        let mut resin = Profile::new(Kind::Resin, "My grey");
        let mut needed = vec![
            ("layer_height".to_owned(), 0.1),
            ("exposure".to_owned(), 2.0),
            ("bottom_exposure".to_owned(), 30.0),
        ];
        for stage in ["bottom_lift_1", "normal_lift_1"] {
            needed.push((stage.to_owned(), 5.0));
            needed.push((format!("{stage}_speed"), 1.0));
        }
        for stage in ["bottom_return_1", "normal_return_1"] {
            needed.push((format!("{stage}_speed"), 1.0));
        }
        for (setting, number) in needed {
            let setting = ParamName::new(&setting).unwrap();
            let Value::Number { unit, .. } = resin.values[&setting] else {
                panic!("{} is not a number", setting.as_str());
            };
            let value = Value::Number {
                value: number,
                unit,
            };
            resin.set(&setting, value).unwrap();
        }
        for (setting, text) in [("machine", machine.to_text()), ("resin", resin.to_text())] {
            self.edit(
                "object.set",
                &[
                    ("objects", Value::RefList(vec![plate])),
                    ("name", Value::Text(setting.to_owned())),
                    ("value", Value::Text(text)),
                ],
            );
        }
        for (setting, value) in resin.values {
            self.edit(
                "step.set",
                &[
                    ("step", Value::Ref(Some(step))),
                    ("name", Value::Text(setting.as_str().to_owned())),
                    ("value", value),
                ],
            );
        }
    }

    /// Waits until every step is worked out, which Slice needs, slices as the Slice command of the
    /// menu does, and waits until the job has ended.
    fn slice(&mut self) {
        self.settle();
        let run = CommandId::parse(CMD_SLICE).unwrap();
        self.app().invoke(&run);
        self.finish_jobs();
    }

    /// Draws frames until a control named `label` is there, which a worker may still make.
    fn wait_for_label(&mut self, label: &str) {
        let deadline = Instant::now() + Duration::from_secs(300);
        while self.harness.query_by_label(label).is_none() {
            assert!(Instant::now() < deadline, "{label} did not show");
            std::thread::sleep(Duration::from_millis(5));
            self.harness.step();
        }
    }
}

#[test]
fn a_slice_run_opens_preview_and_shows_the_numbers() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    assert_eq!(window.app().dock().workspace(), Workspace::Prepare);
    window.slice();
    assert_eq!(window.app().dock().workspace(), Workspace::Preview);
    window.wait_for_label("Layer 51 of 100");
    window.harness.get_by_label("100 layers");
    // The summary tells the whole print and its parts, so both units show more than once.
    for unit in [" min", " ml"] {
        let mut told = window.harness.query_all_by_label_contains(unit);
        assert!(told.next().is_some(), "{unit}");
    }
    window.harness.get_by_label("Layer picture");
    // The 3D view has its layer slider in Preview.
    window
        .harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Layer");
}

#[test]
fn an_empty_plate_says_so_and_a_change_marks_the_slice_old() {
    let mut window = Window::new(None);
    let preview = Value::Choice("preview".to_owned());
    window.edit("workspace.show", &[("workspace", preview)]);
    window
        .harness
        .get_by_label("Nothing to slice. Add a model in Prepare.");
    window.harness.get_by_label("Go to Prepare");
    window.ready_to_slice();
    window.edit("app.auto_slice", &[("on", Value::Bool(false))]);
    window.slice();
    window.wait_for_label("Layer 51 of 100");
    let by = Value::Point3(glam::DVec3::X);
    window.edit("object.move", &[("by", by)]);
    window.harness.get_by_label("Out of date: solid was moved.");
    window.harness.get_by_label("Slice again");
}

#[test]
fn closing_while_a_print_file_is_written_asks_first() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    let project = window.folder.join("saved.vulcan");
    window.edit("file.save_as", &[("path", Value::Path(project))]);
    window.finish_jobs();
    window.slice();
    assert!(!window.app().session().editor().is_modified());

    let print = window.folder.join("print.pp1m");
    let path = ParamName::new("path").unwrap();
    let settings = ParamValues::from([(path, Value::Path(print))]);
    let save = CommandId::parse("slice.save").unwrap();
    // The file is small: with free workers it can be written before the window closes.
    let (release, released) = std::sync::mpsc::channel::<()>();
    let released = Arc::new(Mutex::new(released));
    let pool = window.app().core.engine.pool();
    let blocked: Vec<_> = (0..pool.stats().workers.len())
        .map(|_| {
            let released = Arc::clone(&released);
            pool.submit(Queue::Background, "test.block", move |_| {
                released.lock().unwrap().recv().ok();
            })
        })
        .collect();
    window
        .app()
        .core
        .engine
        .run(&save, &settings, None)
        .unwrap();

    assert!(window.close());
    window.harness.get_by_label("Close anyway");
    window.click("Cancel");
    drop((release, blocked));
    window.finish_jobs();
}

#[test]
fn the_program_stays_open_when_saving_the_profile_before_it_closes_fails() {
    let mut window = Window::new(None);
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("My grey".to_owned());
    window.edit("profile.new", &[("kind", resin()), ("name", name())]);
    // A folder where the profile's file was takes no save.
    let resins = window.folder.join("data").join("profiles").join("resins");
    let file = std::fs::read_dir(resins).unwrap().next().unwrap();
    let file = file.unwrap().path();
    std::fs::rename(&file, window.folder.join("moved.json")).unwrap();
    std::fs::create_dir(&file).unwrap();
    let at = OpenProfiles::Show(Kind::Resin, "My grey".to_owned());
    window.app().profiles.open(at);
    window.frames();
    let field = window
        .harness
        .get_by_role_and_label(egui::accesskit::Role::SpinButton, "Exposure");
    field.click();
    window.frames();
    window
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    window.harness.event(egui::Event::Text("2.6".to_owned()));
    window.harness.key_press(egui::Key::Enter);
    window.frames();

    assert!(window.close());
    window.harness.get_by_label("Save to My grey").click();

    for _ in 0..4 {
        window.harness.step();
        let output = window.harness.output().viewport_output.values();
        let closes = output
            .flat_map(|viewport| &viewport.commands)
            .any(|command| *command == egui::ViewportCommand::Close);
        assert!(!closes, "the program stays open");
    }
    assert!(window.app().message.is_some(), "the failure is told");
}

#[test]
fn closing_with_unsaved_profile_changes_asks_the_profiles_question() {
    let mut window = Window::new(None);
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("My grey".to_owned());
    window.edit("profile.new", &[("kind", resin()), ("name", name())]);
    let at = OpenProfiles::Show(Kind::Resin, "My grey".to_owned());
    window.app().profiles.open(at);
    window.frames();
    let field = window
        .harness
        .get_by_role_and_label(egui::accesskit::Role::SpinButton, "Exposure");
    field.click();
    window.frames();
    window
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    window.harness.event(egui::Event::Text("2.6".to_owned()));
    window.harness.key_press(egui::Key::Enter);
    window.frames();

    assert!(window.close());
    window.harness.get_by_label("Discard").click();
    window.harness.step();
    let output = window.harness.output().viewport_output.values();
    let asked_again = output
        .flat_map(|viewport| &viewport.commands)
        .any(|command| *command == egui::ViewportCommand::Close);
    assert!(asked_again, "the program closes once the window knows");
}

#[test]
fn a_minimized_window_answers_calls_that_need_no_picture() {
    let mut window = Window::new(None);
    let name = ParamName::new("paths").unwrap();
    let paths = Value::List(vec![Value::Path(window.solid())]);
    window.call_minimized(ControlRequest::RunCommand {
        command: CommandId::parse(CMD_IMPORT).unwrap(),
        params: ParamValues::from([(name, paths)]),
    });
    let ControlAnswer::Jobs(jobs, _) = window.call_minimized(ControlRequest::ListJobs) else {
        panic!("the jobs are listed");
    };
    for until in [
        WaitUntil::JobDone(jobs[0].id.raw()),
        WaitUntil::Seconds(0.05),
    ] {
        let waited = window.call_minimized(ControlRequest::Wait {
            until,
            limit_s: 20.0,
        });
        assert!(matches!(waited, ControlAnswer::Waited { reached: true }));
    }
    assert_eq!(window.models(), 1);
}

#[test]
fn closing_a_minimized_window_with_changes_brings_it_back() {
    let mut window = Window::new(None);
    window.change_project();
    let asked = window.run_minimized(&[egui::ViewportEvent::Close]);
    assert!(asked.contains(&egui::ViewportCommand::CancelClose));
    assert!(asked.contains(&egui::ViewportCommand::Minimized(false)));
}

#[test]
fn every_workspace_opens_by_its_key() {
    let mut window = Window::new(None);
    // The toolkit reports the main shortcut key as `command` beside the platform's own key.
    let held = egui::Modifiers {
        ctrl: !cfg!(target_os = "macos"),
        mac_cmd: cfg!(target_os = "macos"),
        ..egui::Modifiers::COMMAND
    };
    for (key, workspace) in [
        (egui::Key::Num2, Workspace::Support),
        (egui::Key::Num3, Workspace::Preview),
        (egui::Key::Num1, Workspace::Prepare),
    ] {
        window.harness.key_press_modifiers(held, key);
        window.frames();
        assert_eq!(window.app().dock().workspace(), workspace);
    }
}

impl Window {
    /// Gives the model an Edit supports step with one edit that finds nothing to remove, and
    /// selects that step.
    fn lost_edit(&mut self) -> ObjectId {
        let model = self.app().session().selection().primary().unwrap();
        self.edit("support.add", &[("models", Value::RefList(vec![model]))]);
        let kind = Value::Text(EDIT_SUPPORTS.to_owned());
        self.edit(
            "step.add",
            &[("model", Value::Ref(Some(model))), ("kind", kind)],
        );
        let document = self.app().session().editor().document();
        let step = steps_of(document, model)
            .into_iter()
            .find(|&step| crate::lists::is_kind(document, step, EDIT_SUPPORTS))
            .unwrap();
        let spot = Value::Spot {
            at: glam::DVec3::splat(50.0),
            facing: glam::DVec3::NEG_Z,
            origin: 0,
        };
        let values = serde_json::json!({ "spots": value_to_json(&Value::List(vec![spot])) });
        self.edit(
            "step.add_item",
            &[
                ("step", Value::Ref(Some(step))),
                ("setting", Value::Text("edits".to_owned())),
                ("kind", Value::Text("remove".to_owned())),
                ("values", Value::Text(values.to_string())),
            ],
        );
        self.edit("select.set", &[("step", Value::Ref(Some(step)))]);
        self.settle();
        step
    }

    /// Draws until every step has its result.
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(300);
        while !self.app().core.engine.is_settled() {
            assert!(Instant::now() < deadline, "the steps did not end");
            std::thread::sleep(Duration::from_millis(5));
            self.harness.step();
        }
        self.frames();
    }

    fn re_placing(&self) -> bool {
        crate::support::asked_re_place(&self.harness.ctx).is_some()
    }
}

#[test]
fn re_place_goes_to_support_and_ends_with_its_edit_its_project_and_the_workspace() {
    let mut window = Window::new(None);
    window.change_project();
    let step = window.lost_edit();
    let prepare = Value::Choice("prepare".to_owned());
    let ask = |window: &mut Window| {
        window.wait_for_label("Re-place edit 1");
        window.click("Re-place edit 1");
        window.frames();
        assert_eq!(window.app().dock().workspace(), Workspace::Support);
        assert!(window.re_placing());
    };
    assert_eq!(window.app().dock().workspace(), Workspace::Prepare);
    ask(&mut window);

    window.edit("workspace.show", &[("workspace", prepare.clone())]);
    assert!(!window.re_placing(), "leaving Support");

    ask(&mut window);
    let project = window.folder.join("held.vulcan");
    window.edit("file.save_as", &[("path", Value::Path(project.clone()))]);
    window.finish_jobs();
    window.edit("file.open", &[("path", Value::Path(project))]);
    window.finish_jobs();
    window.settle();
    assert!(!window.re_placing(), "another project");

    window.edit("workspace.show", &[("workspace", prepare)]);
    window.edit("select.set", &[("step", Value::Ref(Some(step)))]);
    ask(&mut window);
    window.wait_for_label("Remove edit 1");
    window.click("Remove edit 1");
    window.settle();
    assert!(!window.re_placing(), "the edit is gone");
}

#[test]
fn re_place_ends_the_brush_in_the_support_workspace() {
    let mut window = Window::new(None);
    window.change_project();
    window.lost_edit();
    let support = Value::Choice("support".to_owned());
    window.edit("workspace.show", &[("workspace", support)]);
    let edits = PanelId::parse(EDITS_PANEL).unwrap();
    window.app().dock.show_panel(&edits);
    window.edit("view.tool", &[("tool", Value::Choice("paint".to_owned()))]);
    window.wait_for_label("Re-place edit 1");
    assert_eq!(window.app().tool(), "paint");
    window.click("Re-place edit 1");
    window.frames();
    assert!(window.re_placing());
    assert_eq!(window.app().tool(), "select");
}

#[test]
fn a_brush_left_on_in_prepare_is_off_in_support() {
    let mut window = Window::new(None);
    window.change_project();
    window.edit("view.tool", &[("tool", Value::Choice("paint".to_owned()))]);
    assert_eq!(window.app().tool(), "paint");
    let support = Value::Choice("support".to_owned());
    window.edit("workspace.show", &[("workspace", support)]);
    assert_eq!(window.app().tool(), "select");
}

#[test]
fn esc_ends_the_brush_in_prepare() {
    let mut window = Window::new(None);
    window.change_project();
    window.edit("view.tool", &[("tool", Value::Choice("paint".to_owned()))]);
    window.frames();
    assert_eq!(window.app().tool(), "paint");
    window.harness.key_press(egui::Key::Escape);
    window.frames();
    assert_eq!(window.app().tool(), "select");
}

#[test]
fn enter_does_not_save_a_print_file_that_lost_hand_edits() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    window.lost_edit();
    // What the slice reads of the lifted model is worked out on a worker, and until then the run
    // is refused.
    let deadline = Instant::now() + Duration::from_secs(300);
    window.slice();
    while window.app().message.is_some() {
        assert!(Instant::now() < deadline, "{:?}", window.app().message);
        std::thread::sleep(Duration::from_millis(5));
        window.harness.step();
        window.slice();
    }
    window.finish_jobs();
    let print = window.folder.join("print.pp1m");
    let path = ParamName::new("path").unwrap();
    let settings = ParamValues::from([(path, Value::Path(print.clone()))]);
    let save = CommandId::parse("slice.save").unwrap();
    window.app().run(save, settings, None);
    window.frames();
    window.harness.get_by_label("Save anyway");

    window.harness.key_press(egui::Key::Enter);
    window.frames();
    window.finish_jobs();

    assert!(window.harness.query_by_label("Save anyway").is_none());
    assert!(!print.exists());
}

#[test]
fn the_save_dialog_offers_the_machines_ending() {
    let asked = Asked::default();
    let mut window = Window::new(None);
    window.app().dialogs = Some(Box::new(Cancelled(Arc::clone(&asked))));
    let (plate, _) = slice_step(window.app().session().editor().document()).unwrap();
    let name = Value::Text("Elegoo Saturn".to_owned());
    let settings = [("plate", Value::Ref(Some(plate))), ("name", name)];
    window.edit("plate.set_machine", &settings);
    let project = window.folder.join("name.vulcan");
    window.edit("file.save_as", &[("path", Value::Path(project))]);
    window.finish_jobs();

    window
        .app()
        .invoke(&CommandId::parse("slice.save").unwrap());
    window.frames();

    let offered = (vec!["ctb".to_owned()], "name.ctb".to_owned());
    assert_eq!(*asked.lock().unwrap(), [offered]);
}

/// The panel of the graph.
fn graph_panel() -> PanelId {
    PanelId::parse("graph.view").unwrap()
}

impl Window {
    /// Shows Prepare with the graph in front of the panels it shares the bottom dock with, in a
    /// window tall enough for a chain of steps to lie in it.
    fn show_graph(&mut self) {
        self.harness.set_size(egui::vec2(1600.0, 2400.0));
        self.show("prepare");
        self.app().dock.show_panel(&graph_panel());
        self.frames();
    }
}

#[test]
fn view_panels_opens_and_closes_the_graph_in_every_workspace() {
    let mut window = Window::new(None);
    let graph = graph_panel();
    let entry = |window: &mut Window| {
        window.click("View");
        window.click("Panels");
        let role = egui::accesskit::Role::CheckBox;
        let entry = window.harness.get_by_role_and_label(role, "Graph");
        let checked = entry.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        entry.click();
        window.frames();
        window.harness.key_press(egui::Key::Escape);
        window.frames();
        checked
    };
    for workspace in ["prepare", "support", "preview"] {
        window.show(workspace);
        let shown = window.app().dock().is_visible(&graph);
        assert_eq!(entry(&mut window), shown, "{workspace}");
        assert_eq!(
            window.app().dock().is_visible(&graph),
            !shown,
            "{workspace}"
        );
        assert_eq!(entry(&mut window), !shown, "{workspace}");
        assert_eq!(window.app().dock().is_visible(&graph), shown, "{workspace}");
    }
    // Opened in Support, it is still open there in the next run.
    window.show("support");
    entry(&mut window);
    window.restart(None);
    window.show("support");
    assert!(window.app().dock().is_visible(&graph));
}

#[test]
fn prepare_has_the_graph_behind_the_issues() {
    let mut window = Window::new(None);
    let graph = graph_panel();
    let issues = PanelId::parse("lists.issues").unwrap();
    let tasks = PanelId::parse("lists.tasks").unwrap();
    let dock = window.app().dock();
    assert!(dock.is_visible(&graph));
    assert!(dock.same_tab_group(&graph, &issues));
    assert!(dock.same_tab_group(&graph, &tasks));
    assert!(dock.panel_rect(&issues).is_some());
    assert!(dock.panel_rect(&graph).is_none());
}

#[test]
fn a_saved_layout_from_the_graph_workspace_opens_in_prepare() {
    let folder = scratch_dir();
    let path = folder.join(LAYOUTS_FILE);
    let graph = graph_panel();
    let history = PanelId::parse("lists.history").unwrap();
    // A file with a Graph workspace, whose Prepare has no graph.
    let mut old = default_slots();
    for slots in &mut old {
        slots.bottom.retain(|panel| *panel != graph);
        slots.closed.clear();
        slots.added_closed.clear();
    }
    let (mut dock, _) = Dock::load(path.clone(), old, &strings());
    dock.toggle(&history);
    assert_eq!(dock.save(), Ok(true));
    let bytes = std::fs::read(&path).unwrap();
    let mut saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    saved["graph"] = saved["prepare"].clone();
    std::fs::write(&path, saved.to_string()).unwrap();

    let (mut dock, messages) = Dock::load(path, default_slots(), &strings());

    assert!(messages.is_empty(), "{messages:?}");
    assert_eq!(dock.workspace(), Workspace::Prepare);
    assert!(!dock.is_visible(&history));
    assert!(!dock.is_visible(&graph));
    assert!(dock.toggle(&graph));
    assert!(dock.is_visible(&graph));
    assert!(dock.same_tab_group(&graph, &PanelId::parse("lists.issues").unwrap()));
}

#[test]
fn the_graph_command_opens_the_panel_in_the_workspace_shown() {
    let mut window = Window::new(None);
    window.show("support");
    let graph = graph_panel();
    assert!(!window.app().dock().is_visible(&graph));

    window.edit("layout.toggle_graph", &[]);

    assert_eq!(window.app().dock().workspace(), Workspace::Support);
    assert!(window.app().dock().panel_rect(&graph).is_some());
}

#[test]
fn a_saved_layout_with_the_old_list_opens() {
    let folder = scratch_dir();
    let path = folder.join(LAYOUTS_FILE);
    let old_list = PanelId::parse("lists.problems").unwrap();
    let mut old = default_slots();
    old[0].bottom.insert(1, old_list.clone());
    let (dock, _) = Dock::load(path.clone(), old, &strings());
    assert_eq!(dock.save(), Ok(true));

    let (dock, messages) = Dock::load(path, default_slots(), &strings());

    assert!(messages.is_empty(), "{messages:?}");
    assert!(!dock.visible_panels().contains(&old_list));
    assert!(dock.is_visible(&PanelId::parse("lists.issues").unwrap()));
}

/// Presses the primary button at `from` and takes the pointer to `to` with the button still down.
fn start_drag(window: &mut Window, from: egui::Pos2, to: egui::Pos2) {
    window.harness.drag_at(from);
    window.harness.step();
    window.harness.hover_at(from.lerp(to, 0.5));
    window.harness.step();
    window.harness.hover_at(to);
    window.harness.step();
}

#[test]
fn a_tool_ends_when_preview_opens() {
    let mut window = Window::new(None);
    window.change_project();
    window.edit("view.tool", &[("tool", Value::Choice("move".to_owned()))]);
    assert_eq!(window.app().tool(), "move");

    for workspace in ["preview", "prepare"] {
        let workspace = Value::Choice(workspace.to_owned());
        window.edit("workspace.show", &[("workspace", workspace)]);
        assert_eq!(window.app().tool(), "select");
    }
}

#[test]
fn a_cancelled_drag_lets_the_results_through() {
    let mut window = Window::new(None);
    window.change_project();
    let model = window.app().session().selection().primary().unwrap();
    let frame = window.app().core.engine.evaluator().frames().end(model);
    let on_model = frame.transform_point3(DVec3::splat(2.0));
    let on_plate = window.app().view.screen_point(on_model).unwrap();
    // The Select tool draws a box with this drag.
    start_drag(&mut window, on_plate, on_plate + egui::vec2(60.0, 40.0));

    let paths = Value::List(vec![Value::Path(window.solid())]);
    window.edit(CMD_IMPORT, &[("paths", paths)]);
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(5));
        window.harness.step();
    }
    assert_eq!(window.models(), 1, "the import waits for the drag");

    window.harness.key_press(egui::Key::Escape);
    window.finish_jobs();
    assert_eq!(window.models(), 2);
}

#[test]
fn a_drag_says_its_message_once_at_the_end() {
    let mut window = Window::new(None);
    let [block, other, cutter] = [(), (), ()].map(|()| {
        window.change_project();
        window.app().session().selection().primary().unwrap()
    });
    window.settle();
    let origin = |window: &mut Window, model| {
        let frames = window.app().core.engine.evaluator().frames();
        frames.end(model).transform_point3(DVec3::ZERO)
    };
    for (model, offset) in [
        (other, DVec3::new(3.0, 0.0, 0.0)),
        (cutter, DVec3::splat(2.0)),
    ] {
        let by = origin(&mut window, block) - origin(&mut window, model) + offset;
        let objects = ("objects", Value::RefList(vec![model]));
        window.edit("object.move", &[objects, ("by", Value::Point3(by))]);
    }
    for model in [block, other] {
        let link = |model| Value::Ref(Some(model));
        window.edit(
            "shape.subtract",
            &[("model", link(model)), ("with", link(cutter))],
        );
        window.settle();
    }
    window.edit("select.set", &[("objects", Value::RefList(vec![block]))]);
    window.edit("view.tool", &[("tool", Value::Choice("move".to_owned()))]);
    // The model stands clear of the tool rail and the bars.
    window.edit("view.frame", &[]);
    window.settle();
    window.app().message = None;

    let start = origin(&mut window, block);
    let centre = start + DVec3::splat(5.0);
    let screen = |window: &mut Window, at| window.app().view.screen_point(at).unwrap();
    let along = screen(&mut window, centre + DVec3::X);
    let millimetre = f64::from(along.distance(screen(&mut window, centre)));
    // The X arrow is 90 points long.
    let grab = centre + DVec3::X * (60.0 / millimetre);
    let from = screen(&mut window, grab);
    let to = screen(&mut window, grab + DVec3::X * 5.0);
    start_drag(&mut window, from, to);
    window.frames();
    let moved = origin(&mut window, block);
    assert!(moved.x > start.x, "the drag moves the model: {moved}");
    assert_eq!(window.app().message, None);

    window.harness.drop_at(to);
    window.frames();
    assert!(window.app().message.is_some());
}

impl Window {
    fn show(&mut self, workspace: &str) {
        let workspace = Value::Choice(workspace.to_owned());
        self.edit("workspace.show", &[("workspace", workspace)]);
    }

    /// The state of the slice of the plate.
    fn slice_state(&mut self) -> SliceState {
        let engine = &self.app().core.engine;
        let (plate, _) = slice_step(engine.session().editor().document()).unwrap();
        engine.slice(plate).state
    }

    /// How each slice run fared, oldest first.
    fn runs(&mut self) -> Vec<JobState> {
        let jobs = self.app().core.engine.jobs().iter();
        let mut runs: Vec<_> = jobs
            .filter(|job| job.command.to_string() == CMD_SLICE)
            .map(|job| (job.id, job.state.clone()))
            .collect();
        runs.sort_by_key(|(id, _)| *id);
        runs.into_iter().map(|(_, state)| state).collect()
    }

    fn move_model(&mut self) {
        self.edit("object.move", &[("by", Value::Point3(DVec3::X))]);
    }
}

#[test]
fn preview_slices_by_itself() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    window.settle();
    assert_eq!(window.runs(), []);
    let selected = window.app().session().selection().primary();
    window.show("preview");
    window.finish_jobs();
    assert_eq!(window.slice_state(), SliceState::Ready);
    assert_eq!(window.app().dock().workspace(), Workspace::Preview);
    assert_eq!(window.app().session().selection().primary(), selected);
    assert_eq!(window.app().message, None);
}

#[test]
fn a_change_stops_the_run_and_starts_a_new_one() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    window.settle();
    let id = CommandId::parse("workspace.show").unwrap();
    let name = ParamName::new("workspace").unwrap();
    let preview = ParamValues::from([(name, Value::Choice("preview".to_owned()))]);
    window.app().core.engine.run(&id, &preview, None).unwrap();
    // One frame at a time: the run is taken in at the start of the next one, so it still runs.
    let deadline = Instant::now() + Duration::from_secs(300);
    while window.runs().is_empty() {
        window.harness.step();
        assert!(Instant::now() < deadline, "no run started");
    }
    window.move_model();
    window.settle();
    window.finish_jobs();
    assert_eq!(window.runs(), [JobState::Cancelled, JobState::Done]);
    assert_eq!(window.slice_state(), SliceState::Ready);
}

#[test]
fn a_failed_slice_is_not_tried_again_until_something_changes() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    window.settle();
    // A file where the folder of the layers belongs, so that no slice can be written.
    let slots = std::fs::read_dir(window.folder.join("data").join("recovery")).unwrap();
    for slot in slots {
        std::fs::write(slot.unwrap().path().join("slices"), "").unwrap();
    }
    window.show("preview");
    window.finish_jobs();
    for _ in 0..20 {
        window.harness.step();
    }
    let runs = window.runs();
    assert_eq!(runs.len(), 1);
    assert!(matches!(runs[0], JobState::Failed(_)), "{runs:?}");
    assert_eq!(window.app().message, None);
    window.move_model();
    window.settle();
    window.finish_jobs();
    assert_eq!(window.runs().len(), 2);
}

#[test]
fn with_auto_slice_off_nothing_starts() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    window.edit("app.auto_slice", &[("on", Value::Bool(false))]);
    window.settle();
    window.show("preview");
    window.move_model();
    window.settle();
    assert_eq!(window.runs(), []);
    assert_eq!(window.slice_state(), SliceState::Nothing);
    window.restart(None);
    assert!(!window.app().preferences().auto_slice);
}

#[test]
fn the_issues_open_the_list_of_printers() {
    let mut window = Window::over(scratch_dir(), None);
    window.change_project();
    assert!(!egui::Popup::is_any_open(&window.harness.ctx));
    let role = egui::accesskit::Role::Button;
    let button = window.harness.get_by_role_and_label(role, "Choose printer");
    button.click();
    window.frames();
    assert!(egui::Popup::is_any_open(&window.harness.ctx));
}

/// The part of the control at `rect` that shows: what of its widget takes input.
fn shown_part(ctx: &egui::Context, rect: egui::Rect) -> egui::Rect {
    let found = ctx.viewport(|viewport| {
        let layers = viewport.prev_pass.widgets.layers();
        let mut widgets = layers.flat_map(|(_, widgets)| widgets.iter());
        let near = |other: egui::Rect| {
            (other.min - rect.min).length() < 0.5 && (other.max - rect.max).length() < 0.5
        };
        widgets
            .find(|widget| near(widget.rect))
            .map(|widget| widget.interact_rect)
    });
    found.unwrap_or(rect)
}

#[test]
fn nothing_overlaps_in_the_smallest_window() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    let (plate, _) = slice_step(window.app().session().editor().document()).unwrap();
    for setting in ["machine", "resin"] {
        let document = window.app().session().editor().document();
        let held = document.object(plate).unwrap();
        let Some(Value::Text(text)) = held.value(&ParamName::new(setting).unwrap()) else {
            panic!("the plate has no {setting}");
        };
        let mut profile = Profile::from_text(text).unwrap();
        profile.name = format!("A {setting} with a name far too long for the bar of a window");
        window.edit(
            "object.set",
            &[
                ("objects", Value::RefList(vec![plate])),
                ("name", Value::Text(setting.to_owned())),
                ("value", Value::Text(profile.to_text())),
            ],
        );
    }
    let size = egui::vec2(900.0, 600.0);
    window.harness.set_size(size);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    for workspace in ["prepare", "support", "preview", "graph"] {
        // The last round has the graph in front in Prepare.
        match workspace {
            "graph" => {
                window.show("prepare");
                window.app().dock.show_panel(&graph_panel());
                window.frames();
            }
            _ => window.show(workspace),
        }
        window.settle();
        window.finish_jobs();
        let reply = window.call(ControlRequest::ListControls);
        let Ok(ControlAnswer::Controls(controls)) = reply else {
            panic!("{reply:?}");
        };
        let rect = |control: &ControlInfo| {
            let [x, y, width, height] = control.rect.map(|value| value as f32);
            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(width, height))
        };
        let (panels, controls): (Vec<_>, Vec<_>) =
            controls.iter().partition(|control| control.kind == "panel");
        let mut shown: Vec<(Option<usize>, egui::Rect, &str)> = Vec::new();
        for control in controls {
            let whole = rect(control);
            let name = &control.name;
            assert!(
                whole.left() >= 0.0 && whole.right() <= size.x,
                "{workspace}: {name} lies outside at {whole:?}"
            );
            let part = shown_part(&window.harness.ctx, whole);
            // A control scrolled out of its panel shows no part.
            if !part.is_positive() {
                continue;
            }
            let panel = panels
                .iter()
                .position(|panel| rect(panel).contains(part.center()));
            match panel.map(|at| rect(panels[at])) {
                Some(panel) => assert!(
                    whole.left() >= panel.left() - 1.0 && whole.right() <= panel.right() + 1.0,
                    "{workspace}: {name} at {whole:?} is cut off by its panel {panel:?}"
                ),
                None => assert!(
                    screen.contains_rect(whole),
                    "{workspace}: {name} lies outside at {whole:?}"
                ),
            }
            for &(other_panel, other, other_name) in &shown {
                let shared = part.intersect(other);
                // A node of the graph, its tick box and its ports lie on one another.
                let node = name.ends_with("solid") && other_name.ends_with("solid");
                let held = workspace == "graph" && node;
                assert!(
                    held || other_panel != panel || shared.width() <= 1.0 || shared.height() <= 1.0,
                    "{workspace}: {name} and {other_name} overlap"
                );
            }
            shown.push((panel, part, name));
        }
        // The bar keeps its buttons in the row of its lists.
        let row = |name: &str| {
            let found = shown.iter().find(|(_, _, other)| *other == name);
            found.map(|(_, rect, _)| rect.center().y)
        };
        let lists = row("Printer").expect("the bar shows");
        for button in ["Resin", "Slice", "Save print"] {
            let at = row(button).expect("the bar shows it whole");
            assert!(
                (at - lists).abs() < 4.0,
                "{workspace}: {button} left the row"
            );
        }
    }
}

/// The kinds of control a person sets something with: button, tick box, choice and slider.
const SET_WITH: [&str; 7] = [
    "button",
    "check_box",
    "radio_button",
    "spin_button",
    "slider",
    "combo_box",
    "switch",
];

/// Left out as menu entries: the headings of the menu bar, which only open their menus.
const MENU_HEADS: [&str; 6] = ["File", "Edit", "Object", "Step", "View", "Help"];

/// Left out as rows of lists: the rows of Objects and Steps, named by the model and its steps.
const LIST_ROWS: [&str; 10] = [
    "solid",
    "Import",
    "Repair",
    "Drain holes",
    "Fill hollow",
    "Skin",
    "Cut",
    "Boolean",
    "Supports",
    "Edit supports",
];

impl Window {
    /// The words that show at `pos` once the pointer rests there and did not show before.
    fn hover_words(&mut self, pos: egui::Pos2) -> Vec<String> {
        self.harness.event(egui::Event::PointerGone);
        self.frames();
        let before = self.words();
        self.harness.hover_at(pos);
        self.frames();
        let mut after = self.words();
        after.retain(|id, _| !before.contains_key(id));
        after.into_values().collect()
    }

    /// The plain texts of the last drawn pass.
    fn words(&self) -> BTreeMap<egui::accesskit::NodeId, String> {
        let labels = self.harness.query_all_by_role(egui::accesskit::Role::Label);
        labels
            .filter_map(|label| {
                let node = label.accesskit_node();
                let words = node.value().or_else(|| node.label())?;
                Some((node.locate().0, words))
            })
            .collect()
    }

    /// Hovers each control not judged yet and notes those that say no more than their name.
    fn judge(
        &mut self,
        workspace: &str,
        judged: &mut BTreeSet<(String, String)>,
        silent: &mut Vec<String>,
    ) {
        self.settle();
        self.finish_jobs();
        let reply = self.call(ControlRequest::ListControls);
        let Ok(ControlAnswer::Controls(controls)) = reply else {
            panic!("{reply:?}");
        };
        for control in controls {
            let kind = control.kind.clone();
            let name = control.name.as_str();
            if !SET_WITH.contains(&kind.as_str())
                || kind == "button" && (MENU_HEADS.contains(&name) || LIST_ROWS.contains(&name))
                || !judged.insert((control.name.clone(), kind.clone()))
            {
                continue;
            }
            let [x, y, width, height] = control.rect.map(|value| value as f32);
            let rect = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(width, height));
            let part = shown_part(&self.harness.ctx, rect);
            if !part.is_positive() {
                judged.remove(&(control.name.clone(), kind));
                continue;
            }
            let words = self.hover_words(part.center());
            if words.iter().all(|word| word.trim() == control.name) {
                silent.push(format!("{workspace}: {kind} {:?}", control.name));
            }
        }
    }

    /// Imports two models and gives the first a step of every kind.
    fn every_step(&mut self) -> (ObjectId, Vec<ObjectId>) {
        self.ready_to_slice();
        let (model, _) = self.chain();
        self.change_project();
        let (other, _) = self.chain();
        let select = [("objects", Value::RefList(vec![model]))];
        self.edit("select.set", &select);
        for kind in [
            "place",
            "repair",
            "hollow",
            "holes",
            "fill",
            "skin",
            "cut",
            "supports",
            "edit_supports",
        ] {
            let kind = Value::Text(format!("step.{kind}"));
            self.edit("step.add", &[("kind", kind)]);
        }
        self.edit("shape.subtract", &[("with", Value::Ref(Some(other)))]);
        self.settle();
        let (_, chain) = self.chain();
        (model, chain)
    }
}

/// Why a lift stage has a long name.
const STAGE: &str = "it tells the stages of one movement apart";

/// The names that need more than three words, each with why.
const LONG_NAMES: [(&str, &str); 13] = [
    ("Grey for half time", "it says what the grey is for"),
    ("Lift distance stage 1", STAGE),
    ("Bottom lift distance stage 1", STAGE),
    ("Lift distance stage 2", STAGE),
    ("Bottom lift distance stage 2", STAGE),
    ("Lift speed stage 1", STAGE),
    ("Bottom lift speed stage 1", STAGE),
    ("Lift speed stage 2", STAGE),
    ("Bottom lift speed stage 2", STAGE),
    ("Return speed stage 1", STAGE),
    ("Bottom return speed stage 1", STAGE),
    ("Return speed stage 2", STAGE),
    ("Bottom return speed stage 2", STAGE),
];

/// The words of `label` and of the labels of the settings and choices of `defs`.
fn long_names(label: &str, defs: &[ParamDef], long: &mut BTreeSet<String>) {
    let mut names = vec![label];
    for def in defs {
        names.push(&def.label);
        match &def.ty {
            ParamType::Choice { options } => {
                names.extend(options.iter().map(|option| option.label.as_str()));
            }
            ParamType::Items { kinds, .. } => {
                for kind in kinds {
                    long_names(&kind.label, kind.params.defs(), long);
                }
            }
            _ => {}
        }
    }
    let long_ones = names
        .into_iter()
        .filter(|name| name.split_whitespace().count() > 3);
    long.extend(long_ones.map(str::to_owned));
}

#[test]
fn names_are_brief() {
    let mut window = Window::new(None);
    let registry = window.app().session().registry();
    let mut long = BTreeSet::new();
    for command in registry.commands() {
        long_names(&command.label, command.params.defs(), &mut long);
    }
    for kind in registry.catalog().kinds() {
        long_names(&kind.label, kind.params.defs(), &mut long);
    }
    for kind in [
        Kind::Machine,
        Kind::Resin,
        Kind::SupportType,
        Kind::SupportRules,
    ] {
        for field in fields(kind) {
            long_names("", std::slice::from_ref(&field.def), &mut long);
        }
    }
    for (name, _) in LONG_NAMES {
        assert!(long.remove(name), "{name} needs no exception");
    }
    assert_eq!(long, BTreeSet::new());
}

#[test]
fn every_control_says_what_it_does() {
    let mut window = Window::new(None);
    let (model, chain) = window.every_step();
    window.slice();
    window.harness.set_size(egui::vec2(1600.0, 2400.0));
    window.harness.ctx.all_styles_mut(|style| {
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let mut judged = BTreeSet::new();
    let mut silent = Vec::new();
    for workspace in ["prepare", "support", "preview", "graph"] {
        match workspace {
            "graph" => window.show_graph(),
            _ => window.show(workspace),
        }
        let Ok(ControlAnswer::Tools(tools)) = window.call(ControlRequest::ListTools) else {
            panic!("the tools are listed");
        };
        for tool in tools {
            let request = ControlRequest::SetTool {
                tool: tool.id,
                on: true,
                options: ParamValues::new(),
            };
            // A tool that cannot be turned on here is refused and shows nothing of its own.
            let _ = window.call(request);
            window.frames();
            window.judge(workspace, &mut judged, &mut silent);
        }
        for &step in &chain {
            let select = [
                ("objects", Value::RefList(vec![model])),
                ("step", Value::Ref(Some(step))),
            ];
            window.edit("select.set", &select);
            window.judge(workspace, &mut judged, &mut silent);
        }
    }
    assert!(silent.is_empty(), "{}", silent.join("\n"));
}

#[test]
fn keys_walk_the_layers_and_change_the_look_of_the_view() {
    let mut window = Window::new(None);
    window.ready_to_slice();
    window.slice();
    window.wait_for_label("Layer 51 of 100");
    let shift = egui::Modifiers::SHIFT;
    // The toolkit reports the main shortcut key as `command` beside the platform's own key.
    let ends = egui::Modifiers {
        ctrl: !cfg!(target_os = "macos"),
        mac_cmd: cfg!(target_os = "macos"),
        ..egui::Modifiers::COMMAND
    };
    for (held, key, layer) in [
        (ends, egui::Key::PageUp, 99),
        (shift, egui::Key::PageDown, 89),
        (ends, egui::Key::PageDown, 0),
        (shift, egui::Key::PageUp, 10),
    ] {
        window.harness.key_press_modifiers(held, key);
        window.frames();
        assert_eq!(window.app().session().view_state().layer, layer, "{key:?}");
    }

    window.harness.key_press_modifiers(shift, egui::Key::W);
    window.frames();
    window.click("Look");

    let wireframe = window.harness.get_by_label("Wireframe");
    let on = wireframe.accesskit_node().toggled();
    assert_eq!(on, Some(egui::accesskit::Toggled::True));
}
