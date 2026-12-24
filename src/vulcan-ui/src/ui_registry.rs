// SPDX-License-Identifier: GPL-3.0-only
//! The interface registry: what mods contribute to the window.
//!
//! The engine registry holds what a mod contributes headless: commands and panels as data.
//! This registry holds the parts that need the interface toolkit: the view that draws a panel,
//! and where a command sits in the menus. A built-in feature registers here as a mod does.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use vulcan_cmd::control::{ControlHandle, control_channel};
use vulcan_cmd::{CommandId, PanelId, Registry};
use vulcan_graph::{NameError, Namespace};

use crate::{PanelContext, sections};

/// The namespace of the interface mod that registers the built-in menu tree. Its entries come
/// first in every section.
const SHELL_NAMESPACE: &str = "shell";

/// A menu of the menu bar.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Menu {
    /// Making, opening, saving and exchanging the project.
    File,
    /// History, deletion, selection and preferences.
    Edit,
    /// What is done to models and groups.
    Object,
    /// What is done to the steps of a model.
    Step,
    /// What the window shows.
    View,
    /// Finding commands and help.
    Help,
}

/// A named group of entries inside a menu or a submenu.
///
/// The ids that a registration may name are the constants of [`crate::sections`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MenuSection(&'static str);

impl MenuSection {
    /// The section with the id `id`.
    pub const fn new(id: &'static str) -> MenuSection {
        MenuSection(id)
    }

    /// The section's id.
    pub fn id(self) -> &'static str {
        self.0
    }
}

/// Where an entry is placed: the closing section of a menu, or a named section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuPlace {
    /// The closing section of the menu: the entry lands after the entries placed before it.
    Menu(Menu),
    /// The section.
    Section(MenuSection),
}

impl From<Menu> for MenuPlace {
    fn from(menu: Menu) -> Self {
        MenuPlace::Menu(menu)
    }
}

impl From<MenuSection> for MenuPlace {
    fn from(section: MenuSection) -> Self {
        MenuPlace::Section(section)
    }
}

/// Draws one panel.
///
/// The view gets the pane: its area is `ui.max_rect()`, and pointer and key input arrive through
/// `ui` as for any widget. One view lives per pane while the pane exists, so a view may
/// keep state between frames.
pub trait PanelView {
    /// Draws the panel into `ui`. `cx` lends what the panel may read and queues what it asks
    /// the shell to do.
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>);
}

/// Makes the view of one pane. The shell calls it once for each pane that shows the panel.
pub type PanelViewFactory = Arc<dyn Fn() -> Box<dyn PanelView> + Send + Sync>;

/// Why an interface registration was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum UiRegistryError {
    /// A mod's namespace is not a valid namespace.
    #[error("`{namespace}` is not a valid mod namespace: {error}")]
    InvalidNamespace {
        /// The text the mod gave.
        namespace: String,
        /// Why it is not a namespace.
        error: NameError,
    },
    /// Two interface mods share a namespace.
    #[error("the interface mod `{0}` is added twice")]
    DuplicateMod(Namespace),
    /// A mod registered a view for a panel outside its own namespace.
    #[error("`{id}` is outside the namespace `{namespace}` of the mod registering it")]
    OutsideNamespace {
        /// The registering mod's namespace.
        namespace: Namespace,
        /// The id given.
        id: String,
    },
    /// No mod registered the panel in the engine registry.
    #[error("the panel `{0}` is not registered")]
    UnknownPanel(PanelId),
    /// No mod registered the command in the engine registry.
    #[error("the command `{0}` is not registered")]
    UnknownCommand(CommandId),
    /// The panel already has a view.
    #[error("the panel `{0}` has two views")]
    DuplicateView(PanelId),
    /// The menu section is not one the menus have.
    #[error("the menu section `{0}` does not exist")]
    UnknownSection(String),
    /// The command already sits in a menu. The payload is the id of the command.
    #[error("`{0}` is placed twice")]
    DuplicatePlacement(String),
}

/// A unit of interface features: a namespace and what it registers for the window.
pub trait UiMod {
    /// The mod's namespace. A panel the mod gives a view lies in it.
    fn namespace(&self) -> &str;

    /// Registers the mod's views and menu entries.
    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError>;
}

/// What one interface mod registers through. It checks each registration against the engine
/// registry and the mod's namespace.
pub struct UiRegistrar<'a> {
    /// The registering mod's namespace.
    namespace: Namespace,
    /// The engine registry the registrations are checked against.
    registry: &'a Registry,
    /// The interface registry being built.
    ui: &'a mut UiRegistry,
    /// The sending side of the program's control channel, handed to every mod.
    control: ControlHandle,
}

impl UiRegistrar<'_> {
    /// The handle through which the mod sends control requests to the program: the calls the
    /// remote server takes (run a command, read the project, simulate mouse and keys). A clone
    /// may be kept and used from any thread. A request is queued and never waits; the program
    /// takes it in its next frame and calls the reply function, on the interface thread inside that
    /// frame, once the request has been handled. A reply function must not wait for
    /// another reply: that blocks the frame that would deliver it. The handle works whether or not
    /// the program has a remote server.
    pub fn control(&self) -> ControlHandle {
        self.control.clone()
    }

    /// The registering mod's namespace.
    pub fn namespace(&self) -> &Namespace {
        &self.namespace
    }

    /// Registers the view of `panel`: `factory` makes the view of each pane that shows it.
    ///
    /// The panel must be registered in the engine registry (`UnknownPanel`) and lie in this
    /// mod's namespace (`OutsideNamespace`). A panel takes one view (`DuplicateView`).
    pub fn panel_view(
        &mut self,
        panel: &PanelId,
        factory: PanelViewFactory,
    ) -> Result<(), UiRegistryError> {
        if self.registry.panel(panel).is_none() {
            return Err(UiRegistryError::UnknownPanel(panel.clone()));
        }
        if panel.namespace() != &self.namespace {
            return Err(UiRegistryError::OutsideNamespace {
                namespace: self.namespace.clone(),
                id: panel.to_string(),
            });
        }
        if self.ui.views.contains_key(panel) {
            return Err(UiRegistryError::DuplicateView(panel.clone()));
        }
        self.ui.views.insert(panel.clone(), factory);
        Ok(())
    }

    /// Places `command` at the end of `place`: the section named, or the closing section of the
    /// menu named.
    ///
    /// The section must be one the menus have (`UnknownSection`). The command must be registered
    /// in the engine registry (`UnknownCommand`), by this mod or by any other. A command sits in
    /// one section, once (`DuplicatePlacement`).
    pub fn menu_item(
        &mut self,
        place: impl Into<MenuPlace>,
        command: &CommandId,
    ) -> Result<(), UiRegistryError> {
        let section = section_of(place.into())?;
        if self.registry.command(command).is_none() {
            return Err(UiRegistryError::UnknownCommand(command.clone()));
        }
        if !self.ui.placed.insert(command.clone()) {
            return Err(UiRegistryError::DuplicatePlacement(command.to_string()));
        }
        self.push_placement(section, command.clone());
        Ok(())
    }

    /// Records the placement of `command` in `section` for this mod; `UiRegistry::build` orders
    /// the records once every mod has registered.
    fn push_placement(&mut self, section: MenuSection, command: CommandId) {
        self.ui.pending.push(Placement {
            namespace: self.namespace.clone(),
            section,
            command,
        });
    }
}

/// The section `place` names, if the menus have it.
fn section_of(place: MenuPlace) -> Result<MenuSection, UiRegistryError> {
    match place {
        MenuPlace::Menu(menu) => Ok(sections::closing_section(menu)),
        MenuPlace::Section(section) if sections::PLACEABLE.contains(&section) => Ok(section),
        MenuPlace::Section(section) => {
            Err(UiRegistryError::UnknownSection(section.id().to_owned()))
        }
    }
}

/// One entry a mod placed, kept until the build orders the entries of every mod.
struct Placement {
    /// The namespace of the mod that placed the entry.
    namespace: Namespace,
    /// The section the entry sits in.
    section: MenuSection,
    /// What a click on the entry starts.
    command: CommandId,
}

/// What the interface mods contribute: the view of each panel and the entries of each section.
#[derive(Default)]
pub struct UiRegistry {
    /// The view factory of each panel that has one.
    views: BTreeMap<PanelId, PanelViewFactory>,
    /// The entries each section holds, in the order `build` fixes. A section with no entry has
    /// no key.
    sections: BTreeMap<MenuSection, Vec<CommandId>>,
    /// The entries placed so far, in registration order; empty once `build` has ordered them.
    pending: Vec<Placement>,
    /// Every command that sits in a section.
    placed: BTreeSet<CommandId>,
}

impl UiRegistry {
    /// The interface registry of `mods`, registered in the order given and checked against
    /// `registry`.
    ///
    /// After every mod has registered, the entries of each section are ordered: first those the
    /// mod of the namespace `shell` placed, in its registration order, then those of every other
    /// mod by namespace ascending, each mod's in its registration order. The order in which
    /// `mods` are given does not change the result.
    ///
    /// A mod's `UiRegistrar::control` handle here is one that no program takes calls from, so a
    /// request the mod sends through it is never answered.
    ///
    /// Each mod's namespace must be a valid one (`InvalidNamespace`) that no earlier mod of
    /// `mods` has (`DuplicateMod`).
    pub fn build(registry: &Registry, mods: &[&dyn UiMod]) -> Result<UiRegistry, UiRegistryError> {
        UiRegistry::build_with_control(registry, mods, control_channel().0)
    }

    /// Builds the registry as `build` does, giving every mod `control` as its
    /// `UiRegistrar::control`.
    pub(crate) fn build_with_control(
        registry: &Registry,
        mods: &[&dyn UiMod],
        control: ControlHandle,
    ) -> Result<UiRegistry, UiRegistryError> {
        let mut ui = UiRegistry::default();
        let mut seen = BTreeSet::new();
        for a_mod in mods {
            let text = a_mod.namespace();
            let namespace =
                Namespace::new(text).map_err(|error| UiRegistryError::InvalidNamespace {
                    namespace: text.to_owned(),
                    error,
                })?;
            if !seen.insert(namespace.clone()) {
                return Err(UiRegistryError::DuplicateMod(namespace));
            }
            let mut registrar = UiRegistrar {
                namespace,
                registry,
                ui: &mut ui,
                control: control.clone(),
            };
            a_mod.register_ui(&mut registrar)?;
        }
        let mut pending = std::mem::take(&mut ui.pending);
        // The sort is stable, so one mod's entries keep their registration order.
        pending.sort_by_key(|placement| {
            (
                placement.namespace.as_str() != SHELL_NAMESPACE,
                placement.namespace.clone(),
            )
        });
        for placement in pending {
            ui.sections
                .entry(placement.section)
                .or_default()
                .push(placement.command);
        }
        Ok(ui)
    }

    /// The factory of the view of `panel`, if a mod registered one.
    pub fn panel_view(&self, panel: &PanelId) -> Option<&PanelViewFactory> {
        self.views.get(panel)
    }

    /// The entries of `place`, in placement order: first those the interface mod of the namespace
    /// `shell` placed, in its registration order, then those of every other mod by namespace
    /// ascending, each mod's in its registration order. A menu stands for its closing section.
    pub fn menu_items(&self, place: impl Into<MenuPlace>) -> &[CommandId] {
        let section = match place.into() {
            MenuPlace::Menu(menu) => sections::closing_section(menu),
            MenuPlace::Section(section) => section,
        };
        self.sections.get(&section).map_or(&[], Vec::as_slice)
    }

    /// Whether a mod placed `command` in a section.
    pub fn is_placed(&self, command: &CommandId) -> bool {
        self.placed.contains(command)
    }
}
