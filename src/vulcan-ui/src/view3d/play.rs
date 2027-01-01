// SPDX-License-Identifier: AGPL-3.0-only
//! What moves by itself: the layers playing and the model turning on the plate. Both go by the
//! time that passed, and stop when the view is not shown.

#[cfg(test)]
mod tests;

use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

use eframe::egui::containers::menu::MenuButton;
use eframe::egui::{self, Ui};
use glam::{DQuat, DVec3};
use vulcan_cmd::{CommandDef, MessageDef, ParamValues, Registrar, RegistryError, Value};
use vulcan_graph::QualifiedName;
use vulcan_render::Camera;

use super::bars::View3dText;
use super::section::{options, param, schema};
use super::{Request, Shared, chosen, command_id, lock, name};
use crate::{PanelContext, TextKey};

/// The layers a second at speed 1.
const LAYERS_A_SECOND: f64 = 10.0;

/// The seconds one turn of the turntable takes.
const TURN_SECONDS: f64 = 12.0;

/// The choice that toggles, or leaves the speed as it is.
const KEEP: &str = "keep";

/// Every speed with its choice id and name.
const SPEEDS: [(u32, &str, &str); 6] = [
    (1, "x1", "1×"),
    (2, "x2", "2×"),
    (5, "x5", "5×"),
    (10, "x10", "10×"),
    (25, "x25", "25×"),
    (50, "x50", "50×"),
];

/// Layers being played.
#[derive(Clone, Copy, Debug)]
struct Playing {
    /// The layer reached, with the part of the next one.
    at: f64,
    /// When the frame before was drawn, seconds.
    last: Option<f64>,
}

/// What moves in one view.
#[derive(Debug)]
pub(super) struct Motion {
    speed: u32,
    playing: Option<Playing>,
    /// The layer a play was paused at, which the next play goes on from while it is still shown.
    paused: Option<u32>,
    /// While the turntable turns: when the frame before was drawn, seconds.
    turning: Option<Option<f64>>,
    /// The frame the view was last drawn in.
    drawn: Option<u64>,
}

impl Default for Motion {
    fn default() -> Motion {
        Motion {
            speed: 1,
            playing: None,
            paused: None,
            turning: None,
            drawn: None,
        }
    }
}

impl Motion {
    /// Stops both when frames were drawn without the view, which `frame` shows.
    pub(super) fn follow_frame(&mut self, frame: u64) {
        if self.drawn.is_some_and(|drawn| frame > drawn + 1) {
            self.stop_play();
            self.turning = None;
        }
        self.drawn = Some(frame);
    }

    /// Takes `view.play`: `on` or off, or the other of the two, and a new speed if given. A paused
    /// play goes on from `layer`, the layer shown. A fresh one starts at the lower end `from`,
    /// or without one at `layer`, and at the lowest layer from the top layer `top`.
    pub(super) fn play(
        &mut self,
        on: Option<bool>,
        speed: Option<u32>,
        layer: u32,
        from: Option<u32>,
        top: u32,
    ) {
        self.speed = speed.unwrap_or(self.speed);
        // A new speed alone leaves the play as it is.
        let on = on.unwrap_or(match speed {
            Some(_) => self.playing.is_some(),
            None => self.playing.is_none(),
        });
        if !on {
            self.stop_play();
        } else if self.playing.is_none() {
            let resumes = self.paused.take() == Some(layer) && layer < top;
            let at = match from {
                _ if resumes => layer,
                Some(from) => from,
                None if layer >= top => 0,
                None => layer,
            };
            self.playing = Some(Playing {
                at: at.into(),
                last: None,
            });
        }
    }

    pub(super) fn turn(&mut self, on: Option<bool>) {
        if on.unwrap_or(self.turning.is_none()) {
            self.turning.get_or_insert(None);
        } else {
            self.turning = None;
        }
    }

    /// Keeps the turntable where it stands; it turns on from there.
    pub(super) fn hold(&mut self) {
        if self.turning.is_some() {
            self.turning = Some(None);
        }
    }

    pub(super) fn playing(&self) -> bool {
        self.playing.is_some()
    }

    pub(super) fn turning(&self) -> bool {
        self.turning.is_some()
    }

    /// Pauses the layers, if they are playing.
    pub(super) fn stop_play(&mut self) {
        if let Some(playing) = self.playing.take() {
            self.paused = Some(playing.at as u32);
        }
    }

    pub(super) fn stop_turning(&mut self) {
        self.turning = None;
    }

    /// The layer to show at `time`, seconds, of layers up to `top`; the play ends there.
    pub(super) fn layer(&mut self, time: f64, top: u32) -> Option<u32> {
        let playing = self.playing.as_mut()?;
        let passed = playing.last.map_or(0.0, |last| time - last);
        playing.last = Some(time);
        playing.at += passed * LAYERS_A_SECOND * f64::from(self.speed);
        let layer = playing.at.min(top.into()) as u32;
        if layer >= top {
            self.playing = None;
        }
        Some(layer)
    }

    /// `camera` turned about the upright axis through `pivot` by what the time up to `time`,
    /// seconds, asks for.
    pub(super) fn turned(&mut self, time: f64, camera: &Camera, pivot: DVec3) -> Camera {
        let Some(last) = &mut self.turning else {
            return *camera;
        };
        let passed = last.map_or(0.0, |last| time - last);
        *last = Some(time);
        let turn = DQuat::from_rotation_z(passed / TURN_SECONDS * TAU);
        Camera {
            eye: pivot + turn * (camera.eye - pivot),
            target: pivot + turn * (camera.target - pivot),
            up: turn * camera.up,
            ..*camera
        }
    }

    /// The button that plays the layers and the menu of its speed.
    pub(super) fn controls(&self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let label = cx.strings().text(View3dText::Play);
        let help = cx.strings().text(View3dText::PlayHelp);
        let button = egui::Button::new(label).selected(self.playing());
        if ui.add(button).on_hover_text(help).clicked() {
            cx.run_command(command_id("view.play"), ParamValues::new(), None);
        }
        let shown = SPEEDS.iter().find(|(speed, ..)| *speed == self.speed);
        let shown = shown.map_or("", |(.., label)| label);
        let (response, _) = MenuButton::new(shown).ui(ui, |ui| {
            for (speed, id, label) in SPEEDS {
                if ui.selectable_label(speed == self.speed, label).clicked() {
                    let values = ParamValues::from([(name("speed"), Value::Choice(id.to_owned()))]);
                    cx.run_command(command_id("view.play"), values, None);
                }
            }
        });
        response.on_hover_text(cx.strings().text(View3dText::SpeedHelp));
    }
}

/// `on` and `off` as given; the other choice toggles.
fn switched(choice: &str) -> Option<bool> {
    match choice {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// Registers `view.play` and `view.turntable`.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), RegistryError> {
    let on = || options(&[(KEEP, "Toggle"), ("on", "On"), ("off", "Off")]);
    let keep = || Value::Choice(KEEP.to_owned());
    let mut speeds = vec![(KEEP, "Keep")];
    speeds.extend(SPEEDS.map(|(_, id, label)| (id, label)));

    let key = QualifiedName::parse("view.play_needs_preview").expect("a built-in key is valid");
    registrar.message(MessageDef::new(key.clone(), "Open Preview first."))?;
    let held = Arc::clone(shared);
    let id = command_id("view.play");
    let play = CommandDef::new(id, View3dText::Play.english(), move |_, params| {
        let wanted = chosen(params, "speed");
        let speed = SPEEDS.iter().find(|(_, id, _)| *id == wanted);
        let speed = speed.map(|(speed, ..)| *speed);
        let request = Request::Play(switched(chosen(params, "on")), speed);
        lock(&held).requests.push(request);
        Ok(())
    })
    .with_params(schema(vec![
        param("on", "On", on(), keep()),
        param("speed", "Speed", options(&speeds), keep()),
    ]));
    let held = Arc::clone(shared);
    registrar.command(play.with_enabled_because(move |_, _| lock(&held).preview, key))?;

    let held = Arc::clone(shared);
    let id = command_id("view.turntable");
    let turntable = CommandDef::new(id, View3dText::Turntable.english(), move |_, params| {
        let request = Request::Turntable(switched(chosen(params, "on")));
        lock(&held).requests.push(request);
        Ok(())
    });
    registrar.command(turntable.with_params(schema(vec![param("on", "On", on(), keep())])))
}
