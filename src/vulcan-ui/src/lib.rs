// SPDX-License-Identifier: AGPL-3.0-only
//! The window, its panels and simulated input.

mod arithmetic;
mod button_row;
mod dirs;
mod editors;
#[cfg(test)]
mod fixtures;
mod frame_pacer;
mod generic_panel;
mod gpu;
mod icons;
mod labels;
mod menu;
mod menu_skeleton;
mod navigation;
mod palette;
mod panel_context;
mod prefs;
mod prof;
mod properties;
mod property_heading;
pub mod sections;
mod settings_file;
mod shortcuts;
mod slots;
mod status;
mod strings;
mod theme;
mod top_bar;
mod ui_registry;
mod units;

pub use dirs::{AppDirs, DirsError};
pub use editors::{EditorEnv, FieldValue, ParamChange, ParamEdit, param_field};
pub use icons::Icon;
pub use navigation::{DragGesture, NavAction, NavigationMap, PointerButton, WheelAction};
pub use panel_context::PanelContext;
pub use prefs::{KeymapOverrides, Preferences, RemotePreferences, ThemeChoice};
pub use strings::{Strings, Text, TextKey};
pub use top_bar::{BarEntries, BarEntriesFn, BarEntry, BarGroup, BarItem};
pub use ui_registry::{
    Menu, MenuPlace, MenuSection, PanelEdge, PanelView, PanelViewFactory, UiMod, UiRegistrar,
    UiRegistry, UiRegistryError,
};
