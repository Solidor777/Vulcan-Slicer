// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the window: closing, simulated input and remote control.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::control::{ControlAnswer, ControlReply, ControlRequest, KeysAction};
use vulcan_cmd::{JobState, KeyChord};

use super::*;
use crate::fixtures::{ScratchDir, scratch_dir};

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

impl Window {
    fn new(server: Option<Box<dyn RemoteServer>>) -> Window {
        let folder = scratch_dir();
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
                    app.keep_control_awake(ui.ctx());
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

    /// Imports a tetrahedron, which leaves the project with unsaved changes.
    fn change_project(&mut self) {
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
        self.app().import(vec![path]);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.harness.step();
            let jobs = self.app().core.engine.jobs();
            if !jobs.iter().any(|job| job.state == JobState::Running) {
                break;
            }
            assert!(Instant::now() < deadline, "the import did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frames();
        assert!(self.app().session().editor().is_modified());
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
        let deadline = Instant::now() + Duration::from_secs(30);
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
        .get_by_label("Remote control on at 127.0.0.1:47640");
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
    window
        .harness
        .get_by_label("Let programs on this computer control Vulcan")
        .click();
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
    window.harness.get_by_label("Keys").click();
    window.frames();
    window.harness.get_by_label("Tool: Move");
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
