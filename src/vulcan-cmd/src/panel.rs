// SPDX-License-Identifier: GPL-3.0-only
//! Panels: a mod declares each panel it adds, and the interface draws it.
//!
//! The declaration is data, not drawing code, so the engine needs no interface library and stays
//! headless.

use crate::PanelId;

/// The part of the window a panel docks to until the user moves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockSide {
    /// The left edge.
    Left,
    /// The right edge.
    Right,
    /// The bottom edge.
    Bottom,
    /// The middle of the window, as a tab beside the other centre panels.
    Center,
}

/// The definition of one panel.
#[derive(Debug, Clone)]
pub struct PanelDef {
    /// The panel's id.
    pub id: PanelId,
    /// The panel's English text.
    pub label: String,
    /// The side the panel docks to until the user moves it.
    pub default_dock: DockSide,
}
