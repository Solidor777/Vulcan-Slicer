// SPDX-License-Identifier: AGPL-3.0-only
//! The panels of the Support workspace: the rules, the islands and the hand edits.

use std::sync::Arc;

use vulcan_cmd::{DockSide, Mod, PanelDef, Registrar, RegistryError};

use crate::shell_mod::panel_id;
use crate::{PanelContext, PanelView, UiMod, UiRegistrar, UiRegistryError};

/// Each panel's id, name and side.
const PANELS: [(&str, &str, DockSide); 3] = [
    ("support.rules", "Rules", DockSide::Right),
    ("support.islands", "Islands", DockSide::Bottom),
    ("support.edits", "Hand edits", DockSide::Bottom),
];

/// The namespace of the panels.
const NAMESPACE: &str = "support";

/// The Rules, Islands and Hand edits panels. It is both the engine mod that registers them and
/// the interface mod that draws them.
pub(crate) struct SupportUiMod;

impl Mod for SupportUiMod {
    fn namespace(&self) -> &str {
        NAMESPACE
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        for (id, label, default_dock) in PANELS {
            registrar.panel(PanelDef {
                id: panel_id(id),
                label: label.to_owned(),
                default_dock,
            })?;
        }
        Ok(())
    }
}

impl UiMod for SupportUiMod {
    fn namespace(&self) -> &str {
        NAMESPACE
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        for (id, _, _) in PANELS {
            registrar.panel_view(&panel_id(id), Arc::new(|| Box::new(EmptyView)))?;
        }
        Ok(())
    }
}

/// A panel with nothing in it.
struct EmptyView;

impl PanelView for EmptyView {
    fn ui(&mut self, _ui: &mut egui::Ui, _cx: &mut PanelContext<'_>) {}
}
