// SPDX-License-Identifier: GPL-3.0-only
//! The menu bar, and the one way a menu entry is drawn.
//!
//! The entries of a menu are worked out as data first and drawn second, so what a menu holds
//! does not depend on which menu is open.

use std::path::{Path, PathBuf};

use egui::containers::menu::{MenuButton, MenuConfig};
use vulcan_cmd::{Action, CheckKind, CommandDef, CommandId, PanelId, Session};
use vulcan_graph::{ParamName, ParamType, ParamValues, Value, built_in_name};

use crate::asks::addable_kinds;
use crate::dock::Workspace;
use crate::menu_skeleton::{DynamicList, MENUS, SectionSpec, Slot};
use crate::panel_context::{PanelEffect, PanelEnv, plate_of};
use crate::shell_mod::{CMD_FIND, command_id};
use crate::view3d::{View3dUiMod, picked_hole};
use crate::{Menu, PanelContext, Text, UiRegistry, labels};

/// The command that opens a project.
const CMD_OPEN: &str = "file.open";
/// The command that undoes the last edit.
const CMD_UNDO: &str = "edit.undo";
/// The command that does an undone edit again.
const CMD_REDO: &str = "edit.redo";
/// The command that turns on a tool of the 3D view.
const CMD_TOOL: &str = "view.tool";
/// The command that shows a workspace.
const CMD_WORKSPACE: &str = "workspace.show";
/// The commands of the 3D view whose choices a menu offers without marking one: the layer is a
/// step, and the view holds the look and the colours itself.
const CMD_VIEW_CHOICES: [&str; 4] = ["view.layer", "view.look", "view.body", "view.colours"];

/// What the right-click menu of a model offers, top to bottom, in the 3D view and in the Objects
/// panel.
pub(crate) const MODEL_MENU: &[&str] = &[
    "object.rename",
    "object.set_visible",
    "view.frame",
    "clipboard.copy",
    "clipboard.cut",
    "clipboard.paste",
    "object.copy",
    "object.drop",
    "object.group",
    "object.ungroup",
    "object.set_parent",
    "object.separate",
    "object.set_colour",
    "object.delete",
];

/// The words of the two entries of a model's menu that are not named after their command.
pub(crate) struct ModelWords<'a> {
    /// The entry that hides the selection.
    pub(crate) hide: &'a str,
    /// The entry that deletes the selection while a drain hole is picked.
    pub(crate) delete_model: &'a str,
}

/// Draws the menu of the selected model. Hide is greyed when `shown` is false.
///
/// While a drain hole is picked, the Delete command takes that hole, so the entry then names the
/// model, shows no key and passes the selection.
pub(crate) fn model_menu(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    shown: bool,
    words: &ModelWords<'_>,
) {
    for &command in MODEL_MENU {
        match command {
            "object.set_visible" => {
                let hide = egui::Button::new(words.hide);
                if ui.add_enabled(shown, hide).clicked() {
                    let visible = (built_in_name("visible"), Value::Bool(false));
                    let settings = ParamValues::from([visible]);
                    cx.run_command(command_id(command), settings, None);
                }
            }
            "object.delete" if picked_hole(ui.ctx(), cx.session()).is_some() => {
                if ui.button(words.delete_model).clicked() {
                    let selected = cx.session().selection().ids().to_vec();
                    let objects = (built_in_name("objects"), Value::RefList(selected));
                    let settings = ParamValues::from([objects]);
                    cx.run_command(command_id(command), settings, None);
                }
            }
            _ => cx.command_menu_item(ui, &command_id(command)),
        }
    }
}

/// What one menu entry shows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EntryLook<'a> {
    /// The entry's text.
    pub(crate) text: &'a str,
    /// The first chord that starts the entry's action, as the platform shows it.
    pub(crate) shortcut: Option<&'a str>,
    /// Whether the entry can be chosen now.
    pub(crate) enabled: bool,
    /// The mark the entry carries and whether it is on; `None` for a plain entry.
    pub(crate) check: Option<(CheckKind, bool)>,
    /// Why the entry is off; shown as the hover text while the entry is disabled.
    pub(crate) reason: Option<&'a str>,
    /// Whether a plain entry keeps the width of a mark free, so it lines up with the marked
    /// entries of its list. A marked entry ignores it.
    pub(crate) gutter: bool,
}

/// Draws one menu entry and returns whether it was clicked.
///
/// The entry shows `look.text`, with `look.shortcut` weak at the right edge, as
/// `egui::Button::shortcut_text` places it. A `CheckKind::Toggle` check is drawn as a check
/// box and a `CheckKind::Choice` check as a radio button. The accessible name is the text
/// alone, and the shortcut is reported as the node's keyboard shortcut, so a screen reader and a
/// test find the entry by its name.
pub(crate) fn entry(ui: &mut egui::Ui, look: &EntryLook<'_>) -> bool {
    entry_response(ui, look).clicked()
}

/// Draws the entry `look` describes, as `entry` does, and returns its response, so a caller can
/// give the entry the keyboard focus. An entry that has the keyboard focus carries the focus
/// outline of the theme.
pub(crate) fn entry_response(ui: &mut egui::Ui, look: &EntryLook<'_>) -> egui::Response {
    let mut atoms = egui::Atoms::new(());
    if look.gutter && look.check.is_none() {
        let width = ui.spacing().icon_width;
        atoms.push_right(egui::Atom::custom(
            egui::IdSalt::new("menu_mark_gutter"),
            egui::vec2(width, 0.0),
        ));
    }
    atoms.push_right(look.text);
    if let Some(shortcut) = look.shortcut {
        atoms.push_right(egui::Atom::grow());
        atoms.push_right(egui::RichText::new(shortcut).weak());
    }
    let response = match look.check {
        Some((CheckKind::Toggle, on)) => {
            let mut checked = on;
            ui.add_enabled(look.enabled, egui::Checkbox::new(&mut checked, atoms))
        }
        Some((CheckKind::Choice, on)) => {
            ui.add_enabled(look.enabled, egui::RadioButton::new(on, atoms))
        }
        None => ui.add_enabled(look.enabled, egui::Button::new(atoms)),
    };
    let response = match look.reason {
        Some(reason) if !look.enabled => response.on_disabled_hover_text(reason),
        _ => response,
    };
    let response = response.accessible_name(look.text);
    if let Some(shortcut) = look.shortcut {
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_keyboard_shortcut(shortcut));
    }
    if response.has_focus() {
        // The toolkit draws no outline on a checked row, and only brighter text on the others, so
        // the entry with the keyboard focus gets the shell's focus outline (the stroke of the
        // `active` widget style) on every row alike. The stroke is read from the context's style
        // because the toolkit's menu style clears it in the `Ui` of a menu.
        let active = ui.ctx().global_style().visuals.widgets.active;
        ui.painter().rect_stroke(
            response.rect,
            active.corner_radius,
            active.bg_stroke,
            egui::StrokeKind::Inside,
        );
    }
    response
}

#[cfg(test)]
mod tests;

/// One line of a menu.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MenuEntry {
    /// An entry that starts a command.
    Item {
        /// What a click starts.
        action: Action,
        /// The entry's text.
        text: String,
        /// The first chord that starts the action, as the platform shows it.
        shortcut: Option<String>,
        /// Whether the entry can be chosen now.
        enabled: bool,
        /// The mark the entry carries and whether it is on.
        check: Option<(CheckKind, bool)>,
        /// Why the entry is off, when it is off and the command says so.
        reason: Option<String>,
    },
    /// A command with settings of its own; a click invokes it with them.
    With {
        /// The command.
        command: CommandId,
        /// The settings it gets.
        params: ParamValues,
        /// The entry's text.
        text: String,
        /// Whether the entry can be chosen now.
        enabled: bool,
    },
    /// A recent file; a click opens it.
    Recent {
        /// The file.
        path: PathBuf,
        /// The entry's text.
        text: String,
    },
    /// A greyed-out line of text.
    Note {
        /// The line's text.
        text: String,
    },
    /// A line drawn between two sections.
    Separator,
    /// A submenu.
    Group {
        /// The submenu's text.
        label: String,
        /// The entries of the submenu.
        entries: Vec<MenuEntry>,
    },
}

/// The menu bar of one frame: what it reads to work out and draw its menus.
#[derive(Clone, Copy)]
pub(crate) struct MenuBar<'a> {
    /// The session and the user's settings.
    pub(crate) env: PanelEnv<'a>,
    /// Where each command sits in the menus.
    pub(crate) placements: &'a UiRegistry,
    /// The recent files, newest first.
    pub(crate) recent: &'a [PathBuf],
    /// The panels not hidden.
    pub(crate) visible: &'a [PanelId],
    /// The 3D view, which says which tool is on and which of its choices cannot be made now.
    pub(crate) view: &'a View3dUiMod,
    /// The workspace that shows.
    pub(crate) workspace: Workspace,
}

impl MenuBar<'_> {
    /// Draws the bar into `ui` and returns the commands of the entries clicked this frame. A
    /// click on a recent file adds the run of the open command to `effects`.
    ///
    /// The menus stand in the order of `MENUS`. A menu with no entries is not drawn.
    pub(crate) fn show(&self, ui: &mut egui::Ui, effects: &mut Vec<PanelEffect>) -> Vec<CommandId> {
        let mut chosen = Vec::new();
        let session = self.env.session();
        egui::MenuBar::new().ui(ui, |ui| {
            for spec in &MENUS {
                let entries = self.entries(spec.menu);
                if !entries.is_empty() {
                    let title = self.env.strings.text(spec.title);
                    if spec.keep_open {
                        let behavior = egui::PopupCloseBehavior::CloseOnClickOutside;
                        let config = MenuConfig::new().close_behavior(behavior);
                        MenuButton::new(title)
                            .config(config)
                            .ui(ui, |ui| draw(ui, session, &entries, &mut chosen, effects));
                    } else {
                        ui.menu_button(title, |ui| {
                            draw(ui, session, &entries, &mut chosen, effects)
                        });
                    }
                }
            }
            ui.separator();
            self.workspaces(ui, effects);
            ui.separator();
            self.find(ui, &mut chosen);
        });
        chosen
    }

    /// The switch between the workspaces, one button for each, after the menus.
    fn workspaces(&self, ui: &mut egui::Ui, effects: &mut Vec<PanelEffect>) {
        let session = self.env.session();
        let command = command_id(CMD_WORKSPACE);
        let defs = session
            .registry()
            .command(&command)
            .map(|def| def.params.defs());
        let options = defs.into_iter().flatten().find_map(|def| match &def.ty {
            ParamType::Choice { options } => Some(options),
            _ => None,
        });
        for option in options.into_iter().flatten() {
            let on = option.id == self.workspace.key();
            // The name sets the button apart from a panel tab of the same word.
            let strings = self.env.strings;
            let name = strings.format(Text::MenuWorkspace, &[("name", &option.label)]);
            let mut button = ui.selectable_label(on, &option.label).accessible_name(name);
            if let Some(help) = workspace_help(&option.id) {
                button = button.on_hover_text(strings.text(help));
            }
            if button.clicked() && !on {
                effects.extend(choice_effect(session, &command, &option.id));
            }
        }
    }

    /// The button that opens the command search, with its key.
    fn find(&self, ui: &mut egui::Ui, chosen: &mut Vec<CommandId>) {
        let session = self.env.session();
        let command = command_id(CMD_FIND);
        let mut button = egui::Button::new(self.env.strings.text(Text::MenuFind));
        let action = Action::Command(command.clone());
        if let Some(key) = labels::shortcut_text(session, &action, self.env.platform) {
            button = button.shortcut_text(key);
        }
        let help = self.env.strings.text(Text::MenuFindHelp);
        if ui.add(button).on_hover_text(help).clicked() {
            chosen.push(command);
        }
    }

    /// The entries of `menu`, top to bottom.
    ///
    /// Each section of the menu's skeleton holds the entries mods placed in it, the submenus
    /// and the lists the shell builds. A section or submenu with no entries is dropped, and one
    /// separator stands between consecutive sections that hold entries. The Object menu ends
    /// with one submenu for each namespace that has commands no part of a menu holds.
    pub(crate) fn entries(&self, menu: Menu) -> Vec<MenuEntry> {
        let Some(spec) = MENUS.iter().find(|spec| spec.menu == menu) else {
            return Vec::new();
        };
        let mut sections = self.section_entries(spec.sections);
        if menu == Menu::Object {
            sections.push(self.unplaced_groups());
        }
        join_sections(sections)
    }

    /// The entries of each of `sections`, one list for each section.
    fn section_entries(&self, sections: &[SectionSpec]) -> Vec<Vec<MenuEntry>> {
        sections
            .iter()
            .map(|section| self.section(section))
            .collect()
    }

    /// The entries of one section, top to bottom.
    fn section(&self, section: &SectionSpec) -> Vec<MenuEntry> {
        let mut entries = Vec::new();
        for slot in section.slots {
            match slot {
                Slot::Placed => {
                    for id in section.id.iter() {
                        entries.extend(self.placed(self.placements.menu_items(*id)));
                    }
                }
                Slot::Command(command) => {
                    entries.extend(self.command(&command_id(command)));
                }
                Slot::Tool(tool) => entries.extend(self.tool_entry(tool)),
                Slot::Kind(kind) => entries.extend(self.kind_entry(kind)),
                Slot::Submenu(sub) => {
                    let inner = join_sections(self.section_entries(sub.sections));
                    if !inner.is_empty() {
                        entries.push(MenuEntry::Group {
                            label: self.env.strings.text(sub.title).to_owned(),
                            entries: inner,
                        });
                    }
                }
                Slot::Dynamic(DynamicList::Recent) => entries.extend(self.recent_entries()),
                Slot::Dynamic(DynamicList::Panels) => entries.extend(self.panel_entries()),
            }
        }
        entries
    }

    /// The entries of the commands placed in a section.
    fn placed(&self, commands: &[CommandId]) -> Vec<MenuEntry> {
        commands.iter().filter_map(|id| self.command(id)).collect()
    }

    /// The show-or-hide command of every panel that can be hidden, in the order the commands
    /// registered. Each entry reads as the panel's name and carries a check that is on while the
    /// panel is shown.
    fn panel_entries(&self) -> Vec<MenuEntry> {
        let registry = self.env.session().registry();
        let mut entries = Vec::new();
        for def in registry.commands() {
            let Some(panel_id) = self.env.toggles.get(&def.id) else {
                continue;
            };
            let Some(MenuEntry::Item {
                action,
                shortcut,
                enabled,
                reason,
                ..
            }) = self.command(&def.id)
            else {
                continue;
            };
            let text = match registry.panel(panel_id) {
                Some(panel) => panel.label.clone(),
                None => panel_id.to_string(),
            };
            let check = Some((CheckKind::Toggle, self.visible.contains(panel_id)));
            entries.push(MenuEntry::Item {
                action,
                text,
                shortcut,
                enabled,
                check,
                reason,
            });
        }
        entries
    }

    /// The entry that adds a step of the kind `id` to the selected model. `None` when there is
    /// no such step.
    fn kind_entry(&self, id: &str) -> Option<MenuEntry> {
        let session = self.env.session();
        let command = command_id("step.add");
        session.registry().command(&command)?;
        let enabled = self.env.disabled_reason(&command).is_none();
        let kind =
            addable_kinds(session.editor().catalog()).find(|kind| kind.id.to_string() == id)?;
        let value = Value::Text(kind.id.to_string());
        Some(MenuEntry::With {
            command,
            params: ParamValues::from([(built_in_name("kind"), value)]),
            text: kind.label.clone(),
            enabled,
        })
    }

    /// The entry that turns on the tool `id` of the 3D view. `None` when there is no such tool.
    fn tool_entry(&self, id: &str) -> Option<MenuEntry> {
        let session = self.env.session();
        let def = session.registry().command(&command_id(CMD_TOOL))?;
        let option = def.params.defs().iter().find_map(|param| match &param.ty {
            ParamType::Choice { options } => options.iter().find(|option| option.id == id),
            _ => None,
        })?;
        let action = Action::Choice {
            command: def.id.clone(),
            option: option.id.clone(),
        };
        Some(MenuEntry::Item {
            shortcut: self.shortcut(&action),
            text: option.label.clone(),
            enabled: session.is_enabled(&def.id),
            check: None,
            reason: None,
            action,
        })
    }

    /// One entry for each recent file, or a greyed-out note when there are none.
    fn recent_entries(&self) -> Vec<MenuEntry> {
        let strings = self.env.strings;
        if self.recent.is_empty() {
            let text = strings.text(Text::MenuNoRecent).to_owned();
            return vec![MenuEntry::Note { text }];
        }
        self.recent
            .iter()
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let folder = path.parent().unwrap_or(path).display().to_string();
                let args = [("name", name.as_ref()), ("folder", folder.as_str())];
                MenuEntry::Recent {
                    path: path.clone(),
                    text: strings.format(Text::MenuRecentEntry, &args),
                }
            })
            .collect()
    }

    /// The first chord that starts `action`, as the platform shows it.
    fn shortcut(&self, action: &Action) -> Option<String> {
        labels::shortcut_text(self.env.session(), action, self.env.platform)
    }

    /// The entry of the command `id`. `None` for a command no mod registered, and for an
    /// internal command, which no menu shows.
    fn command(&self, id: &CommandId) -> Option<MenuEntry> {
        let def = self.env.session().registry().command(id)?;
        if def.internal {
            return None;
        }
        if let Some(group) = self.choices(def) {
            return Some(group);
        }
        let action = Action::Command(id.clone());
        let reason = self
            .env
            .disabled_reason(id)
            .map(|message| self.env.strings.message(&message));
        Some(MenuEntry::Item {
            text: self.command_text(def),
            shortcut: self.shortcut(&action),
            enabled: reason.is_none(),
            check: None,
            reason,
            action,
        })
    }

    /// The submenu of a command whose choices a menu offers: one entry for each, with its key.
    /// The tool and the workspace mark the one that is on. `None` for any other command.
    fn choices(&self, def: &CommandDef) -> Option<MenuEntry> {
        let current = match def.id.to_string().as_str() {
            CMD_TOOL => Some(self.view.tool()),
            CMD_WORKSPACE => Some(self.workspace.key()),
            id if CMD_VIEW_CHOICES.contains(&id) => None,
            _ => return None,
        };
        let options = def.params.defs().iter().find_map(|param| match &param.ty {
            ParamType::Choice { options } => Some(options),
            _ => None,
        })?;
        let session = self.env.session();
        let command = def.id.to_string();
        let slice = self.env.engine.slice(plate_of(session));
        // The layer command's "none" is the one for a number in place of a step.
        let offered = options.iter().filter(|option| option.id != "none");
        let entries = offered.map(|option| {
            let action = Action::Choice {
                command: def.id.clone(),
                option: option.id.clone(),
            };
            let refused = self.view.refused(&slice, &command, &option.id);
            let reason = refused.map(|why| self.env.strings.text(why).to_owned());
            MenuEntry::Item {
                shortcut: self.shortcut(&action),
                text: option.label.clone(),
                enabled: session.is_enabled(&def.id) && reason.is_none(),
                check: current.map(|current| (CheckKind::Choice, option.id == current)),
                reason,
                action,
            }
        });
        Some(MenuEntry::Group {
            label: self.command_text(def),
            entries: entries.collect(),
        })
    }

    /// The text of the entry of `def`. Undo and redo name the step they would revert or
    /// repeat, when the history has one.
    fn command_text(&self, def: &CommandDef) -> String {
        let env = &self.env;
        let registry = env.session().registry();
        let history = env.session().editor().history();
        let named = match def.id.to_string().as_str() {
            CMD_UNDO => history
                .undo_label()
                .map(|label| (Text::MenuUndoNamed, label)),
            CMD_REDO => history
                .redo_label()
                .map(|label| (Text::MenuRedoNamed, label)),
            _ => None,
        };
        match named {
            Some((text, label)) => {
                let label = env.strings.message(label);
                env.strings.format(text, &[("label", &label)])
            }
            None => labels::command_text(env.strings, registry, env.toggles, def),
        }
    }

    /// One submenu for each namespace that has commands neither a mod placed nor the skeleton
    /// names, in namespace order, each command in registration order. An internal command and the show-or-hide command of a
    /// panel are not listed: the first has no menu, the other is reached through the Panels
    /// list.
    fn unplaced_groups(&self) -> Vec<MenuEntry> {
        let registry = self.env.session().registry();
        let mut groups = Vec::new();
        for namespace in registry.namespaces() {
            let commands = registry.commands().filter(|def| {
                def.id.namespace() == namespace
                    && !self.placements.is_placed(&def.id)
                    && !is_named(&def.id)
                    && !self.env.toggles.contains_key(&def.id)
            });
            let entries: Vec<MenuEntry> =
                commands.filter_map(|def| self.command(&def.id)).collect();
            if !entries.is_empty() {
                let mut letters = namespace.as_str().chars();
                let first = letters.next().into_iter().flat_map(char::to_uppercase);
                groups.push(MenuEntry::Group {
                    label: first.chain(letters).collect(),
                    entries,
                });
            }
        }
        groups
    }
}

/// The hover text of the button of the workspace `id`; none for a workspace without one.
fn workspace_help(id: &str) -> Option<Text> {
    Some(match id {
        "prepare" => Text::PrepareHelp,
        "support" => Text::SupportHelp,
        "preview" => Text::PreviewHelp,
        _ => return None,
    })
}

/// Whether the skeleton of the menus names `command`, in a menu or in one of its submenus.
fn is_named(command: &CommandId) -> bool {
    fn names(sections: &[SectionSpec], command: &str) -> bool {
        let mut slots = sections.iter().flat_map(|section| section.slots);
        slots.any(|slot| match slot {
            Slot::Command(named) => *named == command,
            Slot::Submenu(sub) => names(sub.sections, command),
            _ => false,
        })
    }
    let command = command.to_string();
    MENUS.iter().any(|spec| names(spec.sections, &command))
}

/// The entries of `sections` as one list: empty sections are dropped and one separator stands
/// between consecutive sections.
fn join_sections(sections: Vec<Vec<MenuEntry>>) -> Vec<MenuEntry> {
    let mut joined = Vec::new();
    for section in sections.into_iter().filter(|section| !section.is_empty()) {
        if !joined.is_empty() {
            joined.push(MenuEntry::Separator);
        }
        joined.extend(section);
    }
    joined
}

/// The effect of a choice of the recent file `path`: a run of the open command with the path.
pub(crate) fn open_recent_effect(path: &Path) -> PanelEffect {
    let param = ParamName::new("path").expect("the parameter name is valid");
    let command = CommandId::parse(CMD_OPEN).expect("the built-in command ids are qualified names");
    PanelEffect::Run {
        command,
        params: ParamValues::from([(param, Value::Path(path.to_path_buf()))]),
        gesture: None,
    }
}

/// The effect of a choice of `option` of `command`: a run of the command with its one choice
/// parameter set. `None` for a command with no such parameter.
pub(crate) fn choice_effect(
    session: &Session,
    command: &CommandId,
    option: &str,
) -> Option<PanelEffect> {
    let def = session.registry().command(command)?;
    let param = def
        .params
        .defs()
        .iter()
        .find(|param| matches!(param.ty, ParamType::Choice { .. }))?;
    let value = Value::Choice(option.to_owned());
    Some(PanelEffect::Run {
        command: command.clone(),
        params: ParamValues::from([(param.name.clone(), value)]),
        gesture: None,
    })
}

/// Space, in logical pixels, that `entries_per_column` keeps free above and below a menu column
/// so a full column stays inside the window. The value was set by measuring menus in a small
/// window; it is not read from the toolkit.
const POPUP_EDGE_GAP: f32 = 8.0;

/// How many entries fit in one column of the open menu `ui` without the menu growing taller than
/// the window. At least 1.
///
/// A menu is a popup that egui moves to fit the window but does not scroll or clip, so an entry
/// past the window's bottom edge cannot be clicked; a menu taller than the window is laid out in
/// several columns instead of one.
fn entries_per_column(ui: &egui::Ui) -> usize {
    let spacing = ui.spacing();
    let frame = spacing.menu_margin.sum().y + 2.0 * ui.visuals().window_stroke.width;
    let room = ui.ctx().content_rect().height() - frame - 2.0 * POPUP_EDGE_GAP;
    let pitch = spacing.interact_size.y + spacing.item_spacing.y;
    ((room / pitch).floor() as usize).max(1)
}

/// Draws `entries` into the open menu `ui`, and adds the command of each clicked entry to
/// `chosen`. A clicked recent file adds the run of the open command to `effects`.
///
/// Entries that would not fit the window's height in one column are split over side-by-side
/// columns of `entries_per_column` entries each, so every entry stays on screen. When any entry
/// carries a mark, the plain entries keep the width of a mark free.
fn draw(
    ui: &mut egui::Ui,
    session: &Session,
    entries: &[MenuEntry],
    chosen: &mut Vec<CommandId>,
    effects: &mut Vec<PanelEffect>,
) {
    let gutter = entries.iter().any(|entry| match entry {
        MenuEntry::Item { check, .. } => check.is_some(),
        _ => false,
    });
    let per_column = entries_per_column(ui);
    if entries.len() <= per_column {
        draw_column(ui, session, entries, gutter, chosen, effects);
        return;
    }
    ui.horizontal_top(|ui| {
        for column in entries.chunks(per_column) {
            ui.vertical(|ui| {
                // A menu is as wide as its columns ask, so no column wraps its entries to fit
                // the width the menu had before.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                draw_column(ui, session, column, gutter, chosen, effects);
            });
        }
    });
}

/// Draws a plain entry of the open menu `ui` and returns whether it was clicked. A click closes
/// the menu.
pub(crate) fn plain_entry(ui: &mut egui::Ui, text: &str, enabled: bool, gutter: bool) -> bool {
    let look = EntryLook {
        text,
        shortcut: None,
        enabled,
        check: None,
        reason: None,
        gutter,
    };
    let clicked = entry(ui, &look);
    if clicked {
        ui.close();
    }
    clicked
}

/// Draws `entries` top to bottom in `ui`, as `draw` does for one column. `gutter` is whether
/// the plain entries keep the width of a mark free.
///
/// A click on an entry that carries no mark closes the menu; a click on a marked entry leaves it
/// open, so a held-open menu can change several settings in turn.
fn draw_column(
    ui: &mut egui::Ui,
    session: &Session,
    entries: &[MenuEntry],
    gutter: bool,
    chosen: &mut Vec<CommandId>,
    effects: &mut Vec<PanelEffect>,
) {
    for menu_entry in entries {
        match menu_entry {
            MenuEntry::Item {
                action,
                text,
                shortcut,
                enabled,
                check,
                reason,
            } => {
                let look = EntryLook {
                    text,
                    shortcut: shortcut.as_deref(),
                    enabled: *enabled,
                    check: *check,
                    reason: reason.as_deref(),
                    gutter,
                };
                if entry(ui, &look) {
                    match action {
                        Action::Command(command) => chosen.push(command.clone()),
                        Action::Choice { command, option } => {
                            effects.extend(choice_effect(session, command, option));
                        }
                    }
                    if check.is_none() {
                        ui.close();
                    }
                }
            }
            MenuEntry::With {
                command,
                params,
                text,
                enabled,
            } => {
                if plain_entry(ui, text, *enabled, gutter) {
                    effects.push(PanelEffect::Invoke(command.clone(), params.clone()));
                }
            }
            MenuEntry::Recent { path, text } => {
                if plain_entry(ui, text, true, gutter) {
                    effects.push(open_recent_effect(path));
                }
            }
            MenuEntry::Note { text } => {
                plain_entry(ui, text, false, gutter);
            }
            MenuEntry::Separator => {
                ui.separator();
            }
            MenuEntry::Group { label, entries } => {
                group_button(ui, label, gutter, |ui| {
                    draw(ui, session, entries, chosen, effects)
                });
            }
        }
    }
}

/// Draws the button of a submenu inside the open menu `ui` and shows `contents` in the submenu.
/// Like a plain entry, the button keeps the width of a mark free when `gutter` is set, so its
/// label lines up with the labels of the other entries. The accessible name is `label`.
fn group_button(
    ui: &mut egui::Ui,
    label: &str,
    gutter: bool,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let mut atoms = egui::Atoms::new(());
    if gutter {
        let width = ui.spacing().icon_width;
        atoms.push_right(egui::Atom::custom(
            egui::IdSalt::new("menu_mark_gutter"),
            egui::vec2(width, 0.0),
        ));
    }
    atoms.push_right(label);
    let (response, _) = egui::containers::menu::SubMenuButton::new(atoms).ui(ui, contents);
    response.accessible_name(label);
}
