// SPDX-License-Identifier: AGPL-3.0-only
//! The window, its panels and simulated input.

mod arithmetic;
mod dirs;
mod editors;
#[cfg(test)]
mod fixtures;
mod frame_pacer;
mod gpu;
mod icons;
mod labels;
mod navigation;
mod prefs;
mod prof;
mod settings_file;
mod shortcuts;
mod status;
mod strings;
mod theme;
mod units;

pub use dirs::{AppDirs, DirsError};
pub use editors::{EditorEnv, FieldValue, ParamChange, ParamEdit, param_field};
pub use icons::Icon;
pub use navigation::{DragGesture, NavAction, NavigationMap, PointerButton, WheelAction};
pub use prefs::{KeymapOverrides, Preferences, RemotePreferences, ThemeChoice};
pub use strings::{Strings, Text, TextKey};
