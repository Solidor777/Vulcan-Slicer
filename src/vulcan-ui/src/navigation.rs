// SPDX-License-Identifier: GPL-3.0-only
//! The navigation mapping: which pointer gestures pan, zoom and orbit a view.

use std::collections::HashSet;

use vulcan_cmd::{Key, Modifiers, Platform};

use crate::shortcuts::{key_of, modifiers_of};

#[cfg(test)]
mod tests;

/// A button of the pointing device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerButton {
    /// The main button: the left one of a right-handed mouse.
    Primary,
    /// The middle button, or a press of the wheel.
    Middle,
    /// The second button: the right one of a right-handed mouse.
    Secondary,
}

/// A drag with one button, the modifiers held with it and, optionally, a key held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DragGesture {
    /// The button that is dragged.
    pub button: PointerButton,
    /// The modifiers held during the drag.
    pub modifiers: Modifiers,
    /// A key that must also be held, such as Space, or none.
    pub held_key: Option<Key>,
}

impl DragGesture {
    /// Whether a press of `button` with `modifiers` starts this gesture while the keys `held`
    /// are down: the buttons are the same, the modifiers equal on `platform`, and the held key, if
    /// the gesture names one, is down.
    pub(crate) fn is_pressed_by(
        &self,
        button: egui::PointerButton,
        modifiers: egui::Modifiers,
        platform: Platform,
        held: &HashSet<egui::Key>,
    ) -> bool {
        self.button == nav_button(button)
            && self.modifiers == modifiers_of(modifiers, platform)
            && self
                .held_key
                .is_none_or(|key| held.iter().any(|down| key_of(*down) == Some(key)))
    }
}

/// The gesture button that `button` of the toolkit is, or `Primary` for a button the gestures do
/// not name.
pub(crate) fn nav_button(button: egui::PointerButton) -> PointerButton {
    match button {
        egui::PointerButton::Middle => PointerButton::Middle,
        egui::PointerButton::Secondary => PointerButton::Secondary,
        _ => PointerButton::Primary,
    }
}

/// What turning the wheel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WheelAction {
    /// The wheel zooms about the pointer.
    Zoom,
    /// The wheel scrolls the view.
    Pan,
}

/// A way to move a view that a drag can be mapped to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavAction {
    /// Slides the view.
    Pan,
    /// Changes the magnification.
    Zoom,
    /// Turns a view of a scene about its centre.
    Orbit,
}

impl NavAction {
    /// Every action, in the order a list shows them.
    pub const ALL: [NavAction; 3] = [NavAction::Pan, NavAction::Zoom, NavAction::Orbit];
}

/// The gesture of each navigation action, and what the wheel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavigationMap {
    /// The drag that pans, or none.
    pub pan: Option<DragGesture>,
    /// The drag that zooms, or none.
    pub zoom: Option<DragGesture>,
    /// The drag that orbits, or none.
    pub orbit: Option<DragGesture>,
    /// What turning the wheel does.
    pub wheel: WheelAction,
    /// Whether an orbit in a side camera hands over to the Free camera at that side view; when
    /// false such an orbit does nothing.
    pub(crate) orbit_side_switches_free: bool,
}

impl Default for NavigationMap {
    /// The middle button pans, the secondary button orbits, no drag zooms, the wheel zooms and an
    /// orbit in a side camera does nothing.
    fn default() -> NavigationMap {
        let plain = |button| DragGesture {
            button,
            modifiers: Modifiers::default(),
            held_key: None,
        };
        NavigationMap {
            pan: Some(plain(PointerButton::Middle)),
            zoom: None,
            orbit: Some(plain(PointerButton::Secondary)),
            wheel: WheelAction::Zoom,
            orbit_side_switches_free: false,
        }
    }
}

impl NavigationMap {
    /// The drag mapped to `action`, if it has one.
    pub fn gesture(&self, action: NavAction) -> Option<&DragGesture> {
        match action {
            NavAction::Pan => self.pan.as_ref(),
            NavAction::Zoom => self.zoom.as_ref(),
            NavAction::Orbit => self.orbit.as_ref(),
        }
    }

    /// Maps `gesture` to `action`, or leaves the action with no drag.
    pub fn set_gesture(&mut self, action: NavAction, gesture: Option<DragGesture>) {
        match action {
            NavAction::Pan => self.pan = gesture,
            NavAction::Zoom => self.zoom = gesture,
            NavAction::Orbit => self.orbit = gesture,
        }
    }

    /// Each pair of actions mapped to the same drag, in the order of `NavAction::ALL`.
    pub fn conflicts(&self) -> Vec<(NavAction, NavAction)> {
        let mut conflicts = Vec::new();
        for (index, first) in NavAction::ALL.into_iter().enumerate() {
            for second in NavAction::ALL.into_iter().skip(index + 1) {
                let (a, b) = (self.gesture(first), self.gesture(second));
                if a.is_some() && a == b {
                    conflicts.push((first, second));
                }
            }
        }
        conflicts
    }
}
