// SPDX-License-Identifier: AGPL-3.0-only
//! The window, its panels and simulated input.

mod app;
mod arithmetic;
mod asks;
mod builtin_tree;
mod control;
mod dirs;
mod dock;
mod editors;
#[cfg(test)]
mod fixtures;
mod frame_pacer;
mod gpu;
mod graph;
mod icons;
mod import_unit;
mod invoke;
mod labels;
mod lists;
mod menu;
mod menu_skeleton;
mod navigation;
mod palette;
mod panel_context;
mod pictures;
mod prefs;
mod prefs_window;
mod preview;
mod prof;
#[cfg(feature = "profile")]
mod profiler;
mod profiles;
mod properties;
mod property_heading;
mod recovery_ui;
pub mod sections;
mod settings_file;
mod shape;
mod shell_mod;
mod shell_ui_mod;
mod shortcuts;
mod status;
mod strings;
mod support;
mod theme;
#[cfg(feature = "profile")]
mod toolkit_timers;
mod ui_registry;
mod units;
mod view3d;

pub use app::{ShellApp, ShellConfig, ShellError, run};
pub use dirs::{AppDirs, DirsError};
pub use dock::Workspace;
pub use editors::{EditorEnv, FieldValue, ParamChange, ParamEdit, param_field};
pub use graph::GraphUiMod;
use icons::Icon;
pub use invoke::{FileDialogs, FileKind, PendingPick, PickReply};
pub use lists::ListsUiMod;
pub use navigation::{DragGesture, NavAction, NavigationMap, PointerButton, WheelAction};
pub use panel_context::PanelContext;
pub use pictures::ViewPictures;
pub use prefs::{KeymapOverrides, Preferences, RemotePreferences, ThemeChoice};
#[cfg(feature = "profile")]
pub use profiler::ProfilerUiMod;
pub use strings::{Strings, Text, TextKey};
#[cfg(feature = "profile")]
pub use toolkit_timers::{is_toolkit_timer, toolkit_timers};
pub use ui_registry::{
    Menu, MenuPlace, MenuSection, PanelView, PanelViewFactory, UiMod, UiRegistrar, UiRegistry,
    UiRegistryError,
};
pub use view3d::View3dUiMod;
