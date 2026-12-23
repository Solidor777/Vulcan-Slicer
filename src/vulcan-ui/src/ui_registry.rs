// SPDX-License-Identifier: GPL-3.0-only
//! The interface registry: what mods contribute to the window.
//!
//! The engine registry holds what a mod contributes headless: commands and panels as data.
//! This registry holds the parts that need the interface toolkit: the view that draws a panel,
//! and where a command sits in the menus. A built-in feature registers here as a mod does.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use vulcan_cmd::control::{ControlHandle, control_channel};
use vulcan_cmd::{CheckKind, CommandDef, CommandId, PanelId, Registry};
use vulcan_graph::{NameError, Namespace, ParamType, QualifiedName};

use crate::top_bar::{BarEntries, BarGroup, BarItem};
use crate::{Icon, PanelContext, sections};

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

/// The edge of a panel's pane that its grid of tool buttons sits along.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelEdge {
    /// The left edge of the pane.
    #[default]
    Left,
    /// The right edge of the pane.
    Right,
}

/// Draws one panel.
///
/// The view gets the pane except the grid of tool buttons the panel registered, if any: its area is
/// `ui.max_rect()`, and pointer and key input arrive
/// through `ui` as for any widget. One view lives per pane while the pane exists, so a view may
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
    /// The command already sits in a menu or already has a toolbar button, or the button already
    /// has hold choices. The payload is the id of the command.
    #[error("`{0}` is placed twice")]
    DuplicatePlacement(String),
    /// A slot was registered with no members. The payload is the panel whose grid it was for.
    #[error("a slot in the grid of the panel `{0}` has no members")]
    EmptySlot(PanelId),
    /// Hold choices were registered for a command that has no toolbar button.
    #[error("the command `{0}` has no toolbar button to give hold choices")]
    NoToolbarButton(CommandId),
    /// A top bar toggle was registered for a command whose check is not a toggle.
    #[error("the command `{0}` has no toggle check")]
    NotAToggle(CommandId),
    /// A command of a fixed top bar dropdown has no choice check.
    #[error("the command `{0}` has no choice check")]
    NotAChoice(CommandId),
    /// A top bar number field was registered for a command that has no start function or does not
    /// take exactly one number parameter.
    #[error("the command `{0}` has no start function and one number parameter")]
    NotANumberCommand(CommandId),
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

    /// Adds a toolbar button for `command` after the buttons already registered. The button
    /// shows `icon`.
    ///
    /// The command must be registered in the engine registry (`UnknownCommand`). A command has
    /// one toolbar button (`DuplicatePlacement`); it may also sit in a menu.
    pub fn toolbar_item(&mut self, command: &CommandId, icon: Icon) -> Result<(), UiRegistryError> {
        if self.registry.command(command).is_none() {
            return Err(UiRegistryError::UnknownCommand(command.clone()));
        }
        if self.ui.has_button(command) {
            return Err(UiRegistryError::DuplicatePlacement(command.to_string()));
        }
        self.ui.toolbar.push((command.clone(), icon));
        Ok(())
    }

    /// Adds a button for `command` to the grid of tool buttons of `panel`, after the buttons that
    /// grid already holds. The button shows `icon`. The shell draws the grid, two buttons wide,
    /// along an edge of the panel's pane (`panel_toolbar_edge`), beside its view, and only while
    /// that pane is drawn.
    ///
    /// The panel must be registered in the engine registry (`UnknownPanel`) and the command too
    /// (`UnknownCommand`). A command has one toolbar button, in the shared row or in one panel's
    /// grid (`DuplicatePlacement`); it may also sit in a menu. The panel may lie in any
    /// namespace.
    pub fn panel_toolbar_item(
        &mut self,
        panel: &PanelId,
        command: &CommandId,
        icon: Icon,
    ) -> Result<(), UiRegistryError> {
        if self.registry.panel(panel).is_none() {
            return Err(UiRegistryError::UnknownPanel(panel.clone()));
        }
        if self.registry.command(command).is_none() {
            return Err(UiRegistryError::UnknownCommand(command.clone()));
        }
        if self.ui.has_button(command) {
            return Err(UiRegistryError::DuplicatePlacement(command.to_string()));
        }
        self.ui
            .panel_toolbars
            .entry(panel.clone())
            .or_default()
            .push((command.clone(), icon));
        Ok(())
    }

    /// Adds a tool slot to the grid of tool buttons of `panel`, after the buttons that grid
    /// already holds. A slot is one grid cell that shows the icon of its active member, which
    /// starts as the first of `members`. A click runs the active member; a press held for half a
    /// second, or a secondary click, opens a menu of every member, and choosing one runs it and
    /// makes it the active member. A member run any other way becomes the active member too.
    ///
    /// The panel must be registered in the engine registry (`UnknownPanel`), every member too
    /// (`UnknownCommand`), and the list must not be empty (`EmptySlot`). A member has no other
    /// grid button, sits in no other slot and is listed once (`DuplicatePlacement`); it may also
    /// sit in a menu. The panel may lie in any namespace.
    pub fn panel_toolbar_slot(
        &mut self,
        panel: &PanelId,
        members: &[(CommandId, Icon)],
    ) -> Result<(), UiRegistryError> {
        if self.registry.panel(panel).is_none() {
            return Err(UiRegistryError::UnknownPanel(panel.clone()));
        }
        let Some((first, first_icon)) = members.first() else {
            return Err(UiRegistryError::EmptySlot(panel.clone()));
        };
        let mut seen = BTreeSet::new();
        for (member, _) in members {
            if self.registry.command(member).is_none() {
                return Err(UiRegistryError::UnknownCommand(member.clone()));
            }
            if self.ui.has_button(member) || !seen.insert(member) {
                return Err(UiRegistryError::DuplicatePlacement(member.to_string()));
            }
        }
        self.ui
            .panel_toolbars
            .entry(panel.clone())
            .or_default()
            .push((first.clone(), *first_icon));
        self.ui.slots.insert(first.clone(), members.to_vec());
        Ok(())
    }

    /// Sets the edge of `panel`'s pane that its grid of tool buttons sits along. A panel that
    /// names no edge has its grid on the left.
    ///
    /// The panel must be registered in the engine registry (`UnknownPanel`). A panel names its
    /// edge once (`DuplicatePlacement`).
    pub fn panel_toolbar_edge(
        &mut self,
        panel: &PanelId,
        edge: PanelEdge,
    ) -> Result<(), UiRegistryError> {
        if self.registry.panel(panel).is_none() {
            return Err(UiRegistryError::UnknownPanel(panel.clone()));
        }
        if self.ui.panel_edges.insert(panel.clone(), edge).is_some() {
            return Err(UiRegistryError::DuplicatePlacement(panel.to_string()));
        }
        Ok(())
    }

    /// Gives the toolbar button of `command` choices that open in a pop-up when the button is
    /// pressed and held. A click still runs the command. Each choice is a command with the icon
    /// the button shows while that choice is checked.
    ///
    /// The command must already have a button, in the shared row or in a panel's row
    /// (`NoToolbarButton`), and every choice must be registered in the engine registry
    /// (`UnknownCommand`). A button has one set of hold choices (`DuplicatePlacement`).
    pub fn toolbar_hold_choices(
        &mut self,
        command: &CommandId,
        choices: &[(CommandId, Icon)],
    ) -> Result<(), UiRegistryError> {
        if !self.ui.has_button(command) {
            return Err(UiRegistryError::NoToolbarButton(command.clone()));
        }
        if let Some((unknown, _)) = choices
            .iter()
            .find(|(choice, _)| self.registry.command(choice).is_none())
        {
            return Err(UiRegistryError::UnknownCommand(unknown.clone()));
        }
        if self.ui.hold_choices.contains_key(command) {
            return Err(UiRegistryError::DuplicatePlacement(command.to_string()));
        }
        self.ui
            .hold_choices
            .insert(command.clone(), choices.to_vec());
        Ok(())
    }

    /// Adds a button for `command` to the `group` of the top bar of `panel`, after the items that
    /// group already holds. The button shows `icon`; a click runs the command the way a menu does.
    ///
    /// The panel and the command must be registered in the engine registry (`UnknownPanel`,
    /// `UnknownCommand`). A command has one item in a panel's bar (`DuplicatePlacement`).
    pub fn bar_button(
        &mut self,
        panel: &PanelId,
        group: BarGroup,
        command: &CommandId,
        icon: Icon,
    ) -> Result<(), UiRegistryError> {
        self.check_bar_command(panel, command)?;
        let item = BarItem::Button {
            command: command.clone(),
            icon,
        };
        self.ui.push_bar_item(panel, group, item);
        Ok(())
    }

    /// Adds a toggle for `command` to the `group` of the top bar of `panel`, after the items that
    /// group already holds. The toggle shows `icon`, drawn pressed while the command's check is on;
    /// a click runs the command the way a menu does.
    ///
    /// The panel and the command must be registered in the engine registry (`UnknownPanel`,
    /// `UnknownCommand`), and the command's check must be a toggle (`NotAToggle`). A command has one
    /// item in a panel's bar (`DuplicatePlacement`).
    pub fn bar_toggle(
        &mut self,
        panel: &PanelId,
        group: BarGroup,
        command: &CommandId,
        icon: Icon,
    ) -> Result<(), UiRegistryError> {
        let def = self.check_bar_command(panel, command)?;
        if !matches!(def.checked, Some((CheckKind::Toggle, _))) {
            return Err(UiRegistryError::NotAToggle(command.clone()));
        }
        let item = BarItem::Toggle {
            command: command.clone(),
            icon,
        };
        self.ui.push_bar_item(panel, group, item);
        Ok(())
    }

    /// Adds a dropdown to the `group` of the top bar of `panel`, after the items that group already
    /// holds. Its button shows the entry whose check is on, or `label` while none is; the key
    /// `bar.<name>` in the string tables names the dropdown, and `label` is its English fallback.
    ///
    /// The panel must be registered in the engine registry (`UnknownPanel`). Every command of a
    /// fixed list must be registered (`UnknownCommand`) and have a choice check (`NotAChoice`).
    pub fn bar_dropdown(
        &mut self,
        panel: &PanelId,
        group: BarGroup,
        name: &QualifiedName,
        label: &str,
        entries: BarEntries,
    ) -> Result<(), UiRegistryError> {
        if self.registry.panel(panel).is_none() {
            return Err(UiRegistryError::UnknownPanel(panel.clone()));
        }
        if let BarEntries::Fixed(commands) = &entries {
            for command in commands {
                let Some(def) = self.registry.command(command) else {
                    return Err(UiRegistryError::UnknownCommand(command.clone()));
                };
                if !matches!(def.checked, Some((CheckKind::Choice, _))) {
                    return Err(UiRegistryError::NotAChoice(command.clone()));
                }
            }
        }
        let item = BarItem::Dropdown {
            name: name.clone(),
            label: label.to_owned(),
            entries,
        };
        self.ui.push_bar_item(panel, group, item);
        Ok(())
    }

    /// Adds a number field for `command` to the `group` of the top bar of `panel`, after the items
    /// that group already holds. The field shows the value the command's start function gives for
    /// its one parameter; a committed value runs the command with it.
    ///
    /// The panel and the command must be registered in the engine registry (`UnknownPanel`,
    /// `UnknownCommand`). The command must have a start function and exactly one parameter, a number
    /// (`NotANumberCommand`). A command has one item in a panel's bar (`DuplicatePlacement`).
    pub fn bar_number(
        &mut self,
        panel: &PanelId,
        group: BarGroup,
        command: &CommandId,
    ) -> Result<(), UiRegistryError> {
        let def = self.check_bar_command(panel, command)?;
        let one_number =
            matches!(def.params.defs(), [only] if matches!(only.ty, ParamType::Number { .. }));
        if def.start.is_none() || !one_number {
            return Err(UiRegistryError::NotANumberCommand(command.clone()));
        }
        let item = BarItem::Number {
            command: command.clone(),
        };
        self.ui.push_bar_item(panel, group, item);
        Ok(())
    }

    /// The definition of `command`, once `panel` and `command` are known to the engine registry and
    /// the command has no item in the bar of `panel` yet.
    fn check_bar_command(
        &self,
        panel: &PanelId,
        command: &CommandId,
    ) -> Result<&CommandDef, UiRegistryError> {
        if self.registry.panel(panel).is_none() {
            return Err(UiRegistryError::UnknownPanel(panel.clone()));
        }
        let Some(def) = self.registry.command(command) else {
            return Err(UiRegistryError::UnknownCommand(command.clone()));
        };
        if self.ui.has_bar_command(panel, command) {
            return Err(UiRegistryError::DuplicatePlacement(command.to_string()));
        }
        Ok(def)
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
    /// The buttons of the shared row, in registration order.
    toolbar: Vec<(CommandId, Icon)>,
    /// The buttons of each panel's grid, in registration order.
    panel_toolbars: BTreeMap<PanelId, Vec<(CommandId, Icon)>>,
    /// The edge each panel that named one puts its grid along.
    panel_edges: BTreeMap<PanelId, PanelEdge>,
    /// The members of each tool slot, keyed by the slot's first member, which holds its grid cell.
    slots: BTreeMap<CommandId, Vec<(CommandId, Icon)>>,
    /// The choices each button opens when it is pressed and held, with the icon the button shows
    /// while that choice is checked.
    hold_choices: BTreeMap<CommandId, Vec<(CommandId, Icon)>>,
    /// The top bar items of each panel.
    bars: BTreeMap<PanelId, PanelBar>,
}

/// The top bar items of one panel, by group, in registration order.
#[derive(Default)]
struct PanelBar {
    /// The items of the start group.
    start: Vec<BarItem>,
    /// The items of the end group.
    end: Vec<BarItem>,
}

impl UiRegistry {
    /// Adds `item` after the items of `group` in the bar of `panel`.
    fn push_bar_item(&mut self, panel: &PanelId, group: BarGroup, item: BarItem) {
        let bar = self.bars.entry(panel.clone()).or_default();
        match group {
            BarGroup::Start => bar.start.push(item),
            BarGroup::End => bar.end.push(item),
        }
    }

    /// Whether a button, toggle or number field of `command` is in the bar of `panel`.
    fn has_bar_command(&self, panel: &PanelId, command: &CommandId) -> bool {
        let Some(bar) = self.bars.get(panel) else {
            return false;
        };
        bar.start.iter().chain(&bar.end).any(|item| match item {
            BarItem::Button {
                command: placed, ..
            }
            | BarItem::Toggle {
                command: placed, ..
            }
            | BarItem::Number { command: placed } => placed == command,
            BarItem::Dropdown { .. } => false,
        })
    }

    /// Whether `command` has a button in the shared row or in a panel's row.
    fn has_button(&self, command: &CommandId) -> bool {
        let mut buttons = self
            .toolbar
            .iter()
            .chain(self.panel_toolbars.values().flatten());
        buttons.any(|(placed, _)| placed == command) || self.slot_of(command).is_some()
    }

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

    /// The toolbar buttons, each a command and its icon, in registration order.
    pub fn toolbar_items(&self) -> &[(CommandId, Icon)] {
        &self.toolbar
    }

    /// The buttons of the grid of `panel`, each a command and its icon, in registration order.
    pub fn panel_toolbar_items(&self, panel: &PanelId) -> &[(CommandId, Icon)] {
        self.panel_toolbars.get(panel).map_or(&[], Vec::as_slice)
    }

    /// The edge of `panel`'s pane that its grid of tool buttons sits along: the one the panel
    /// named, else the left edge.
    pub fn panel_toolbar_edge(&self, panel: &PanelId) -> PanelEdge {
        self.panel_edges.get(panel).copied().unwrap_or_default()
    }

    /// The members of the tool slot whose first member is `first`, with the icon each shows, in
    /// registration order; empty when `first` starts no slot.
    pub(crate) fn toolbar_slot(&self, first: &CommandId) -> &[(CommandId, Icon)] {
        self.slots.get(first).map_or(&[], Vec::as_slice)
    }

    /// The first member of the slot that `member` sits in, or `None` when it sits in no slot.
    pub(crate) fn slot_of(&self, member: &CommandId) -> Option<&CommandId> {
        self.slots
            .iter()
            .find(|(_, members)| members.iter().any(|(placed, _)| placed == member))
            .map(|(first, _)| first)
    }

    /// The choices that open when the toolbar button of `command` is pressed and held, with the
    /// icon the button shows while each is checked, in registration order; empty when the button
    /// has none.
    pub fn toolbar_hold_choices(&self, command: &CommandId) -> &[(CommandId, Icon)] {
        self.hold_choices.get(command).map_or(&[], Vec::as_slice)
    }

    /// The top bar items of `group` in the bar of `panel`, in registration order.
    pub fn bar_items(&self, panel: &PanelId, group: BarGroup) -> &[BarItem] {
        let Some(bar) = self.bars.get(panel) else {
            return &[];
        };
        match group {
            BarGroup::Start => &bar.start,
            BarGroup::End => &bar.end,
        }
    }

    /// Whether a mod placed `command` in a section.
    pub fn is_placed(&self, command: &CommandId) -> bool {
        self.placed.contains(command)
    }

    /// Whether `command` is a button in the grid of any panel, or a choice that a button opens
    /// when it is pressed and held.
    pub(crate) fn is_in_a_grid(&self, command: &CommandId) -> bool {
        let is_button = self
            .panel_toolbars
            .values()
            .flatten()
            .any(|(button, _)| button == command);
        is_button
            || self.slot_of(command).is_some()
            || self
                .hold_choices
                .values()
                .flatten()
                .any(|(choice, _)| choice == command)
    }
}
