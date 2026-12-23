// SPDX-License-Identifier: GPL-3.0-only
//! The window's own interface mod: the built-in menu tree and the view of the settings panel.

use std::sync::Arc;

use vulcan_cmd::PanelId;

use crate::builtin_tree::register_builtin_tree;
use crate::properties::PropertiesView;
use crate::shell_mod::PANEL_PROPERTIES;
use crate::{UiMod, UiRegistrar, UiRegistryError};

/// The interface mod of the namespace `app`.
pub(crate) struct ShellUiMod;

impl UiMod for ShellUiMod {
    fn namespace(&self) -> &str {
        "app"
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        register_builtin_tree(registrar)?;
        let properties = PanelId::parse(PANEL_PROPERTIES).expect("a built-in panel id is valid");
        registrar.panel_view(&properties, Arc::new(|| Box::new(PropertiesView)))
    }
}
