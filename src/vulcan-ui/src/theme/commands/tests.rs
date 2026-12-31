// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the theme commands, in a window of its own.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::control::{ControlAnswer, ControlError, ControlReply, ControlRequest, ThemesInfo};

use super::*;
use crate::app::{ShellApp, ShellConfig};
use crate::fixtures::{ScratchDir, scratch_dir};
use crate::prefs::PREFERENCES_FILE;
use crate::theme::stock;
use crate::{AppDirs, shell_mod};

/// A window over an engine of its own, in a test window.
struct Window {
    harness: Harness<'static, Option<ShellApp>>,
    folder: ScratchDir,
}

fn open(folder: &ScratchDir) -> ShellApp {
    let dirs = AppDirs {
        config: folder.join("config"),
        data: folder.join("data"),
    };
    ShellApp::new(ShellConfig::new(dirs)).unwrap()
}

impl Window {
    fn new() -> Window {
        let folder = scratch_dir();
        let app = open(&folder);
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

    fn frames(&mut self) {
        for _ in 0..4 {
            self.harness.step();
        }
    }

    fn restart(&mut self) {
        if let Some(app) = self.harness.state_mut().take() {
            app.close();
        }
        *self.harness.state_mut() = Some(open(&self.folder));
        self.frames();
    }

    /// Sends `request` as a program outside the window does and waits for the answer.
    fn call(&mut self, request: ControlRequest) -> ControlReply {
        let answer = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&answer);
        let app = self.harness.state().as_ref().expect("the window is open");
        app.control()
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

    fn run(&mut self, command: &str, settings: &[(&str, &str)]) -> ControlReply {
        let params: ParamValues = settings
            .iter()
            .map(|&(name, value)| (param_name(name), Value::Text(value.to_owned())))
            .collect();
        self.call(ControlRequest::RunCommand {
            command: shell_mod::command_id(command),
            params,
        })
    }

    /// Makes the own theme "Mine" out of `from`, which chooses it.
    fn copy(&mut self, from: &str) {
        self.run(CMD_COPY, &[("from", from), ("name", "Mine")])
            .unwrap();
    }

    fn themes(&mut self) -> ThemesInfo {
        match self.call(ControlRequest::ReadThemes) {
            Ok(ControlAnswer::Themes(info)) => info,
            other => panic!("{other:?}"),
        }
    }

    fn panel_fill(&self) -> egui::Color32 {
        self.harness.ctx.global_style().visuals.panel_fill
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
fn a_changed_colour_shows_at_once() {
    let mut window = Window::new();
    window.copy("Dark");
    window
        .run(
            CMD_SET_COLOUR,
            &[("theme", "Mine"), ("role", "panel"), ("colour", "#3a1f4a")],
        )
        .unwrap();
    window.harness.step();
    assert_eq!(
        window.panel_fill(),
        egui::Color32::from_rgb(0x3a, 0x1f, 0x4a)
    );
}

#[test]
fn an_own_theme_is_there_after_a_restart() {
    let mut window = Window::new();
    window.copy("Light");
    window
        .run(
            CMD_SET_COLOUR,
            &[("theme", "Mine"), ("role", "panel"), ("colour", "#c0d0e0")],
        )
        .unwrap();
    window.restart();
    assert_eq!(window.themes().chosen, "Mine");
    assert_eq!(
        window.panel_fill(),
        egui::Color32::from_rgb(0xc0, 0xd0, 0xe0)
    );
}

#[test]
fn a_stock_theme_cannot_be_changed() {
    let mut window = Window::new();
    let reply = window.run(
        CMD_SET_COLOUR,
        &[("theme", "Dark"), ("role", "panel"), ("colour", "#000000")],
    );
    assert_eq!(
        reply,
        Err(ControlError::Refused("Copy this theme first.".to_owned()))
    );
    assert!(window.themes().themes[0].changed.is_empty());
}

#[test]
fn deleting_the_theme_in_use_goes_back_to_its_base() {
    let mut window = Window::new();
    window.copy("Light");
    window.run(CMD_DELETE, &[("theme", "Mine")]).unwrap();
    let info = window.themes();
    assert_eq!(info.chosen, "Light");
    assert_eq!(info.themes.len(), 2);
    assert_eq!(window.panel_fill(), stock(Base::Light, Role::Panel));
}

#[test]
fn read_themes_answers_every_role() {
    let mut window = Window::new();
    window.copy("Dark");
    let info = window.themes();
    let names: Vec<&str> = info
        .themes
        .iter()
        .map(|theme| theme.name.as_str())
        .collect();
    assert_eq!(names, ["Dark", "Light", "Mine"]);
    for theme in &info.themes {
        assert_eq!(theme.colours.len(), Role::ALL.len());
    }
}

#[test]
fn a_poor_colour_is_marked() {
    let mut window = Window::new();
    window.copy("Dark");
    let panel = colour_text(stock(Base::Dark, Role::Panel));
    window
        .run(
            CMD_SET_COLOUR,
            &[("theme", "Mine"), ("role", "text"), ("colour", &panel)],
        )
        .unwrap();
    window.run(shell_mod::CMD_SETTINGS, &[]).unwrap();
    window.frames();
    let mark = "Hard to read on Panel: 1.0 of 4.5.";
    let marked = |window: &Window| {
        let named = window.harness.query_by(|node| {
            let name = node.label();
            name.is_some_and(|name| name.contains(mark))
        });
        named.is_some()
    };
    assert!(marked(&window));
    window
        .run(CMD_RESET, &[("theme", "Mine"), ("role", "text")])
        .unwrap();
    window.frames();
    assert!(!marked(&window));
}

#[test]
fn dragging_a_colour_writes_no_file() {
    let mut window = Window::new();
    window.copy("Dark");
    window.run(shell_mod::CMD_SETTINGS, &[]).unwrap();
    window.frames();
    window.harness.get_by_label("Panel colour").click();
    window.frames();
    // The square of the picker lies under its "Automatic" choice, which carries the role's name.
    let choice = window
        .harness
        .get_by_role_and_label(egui::accesskit::Role::RadioButton, "Panel")
        .rect();
    let press = egui::pos2(choice.left() + 50.0, choice.center().y + 100.0);
    let config = window.folder.join("config");
    let preferences = config.join(PREFERENCES_FILE);
    let theme = config.join("themes").join("Mine.json");
    // A save replaces the whole file, so a mark that stays shows that there was none.
    std::fs::write(&preferences, "mark").unwrap();
    std::fs::write(&theme, "mark").unwrap();
    let read = |path| std::fs::read_to_string(path).unwrap();

    window.harness.drag_at(press);
    window.harness.step();
    for step in 1..=4_u8 {
        window
            .harness
            .hover_at(press + egui::vec2(8.0, -6.0) * f32::from(step));
        window.harness.step();
    }
    assert_ne!(window.panel_fill(), stock(Base::Dark, Role::Panel));
    assert_eq!(read(&preferences), "mark");
    assert_eq!(read(&theme), "mark");

    window.harness.drop_at(press + egui::vec2(32.0, -24.0));
    window.frames();
    assert!(read(&theme).contains(&colour_text(window.panel_fill())));
    assert_eq!(read(&preferences), "mark");
}

#[test]
fn all_colours_go_back_at_once() {
    let mut window = Window::new();
    window.copy("Dark");
    for role in ["panel", "node"] {
        window
            .run(
                CMD_SET_COLOUR,
                &[("theme", "Mine"), ("role", role), ("colour", "#3a1f4a")],
            )
            .unwrap();
    }
    window.run(shell_mod::CMD_SETTINGS, &[]).unwrap();
    window.frames();
    window.harness.get_by_label("Reset all colours").click();
    window.frames();
    let info = window.themes();
    let mine = info.themes.iter().find(|theme| theme.name == "Mine");
    assert!(mine.unwrap().changed.is_empty());
}
