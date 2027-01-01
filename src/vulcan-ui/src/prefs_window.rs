// SPDX-License-Identifier: GPL-3.0-only
//! The settings window: pages for the theme, the keyboard shortcuts, slicing, the memory limit
//! and control by other programs.
//!
//! A frame draws the window while the session is borrowed read-only. What the user changed is
//! returned as data, and the shell applies and saves it after the frame.

use std::net::SocketAddr;

use vulcan_cmd::control::server::{RemoteServerError, endpoint_url};
use vulcan_cmd::{Action, Key, KeyChord, KeyLimit, Registry};
use vulcan_graph::{ParamDef, ParamType, ParamValues};

use crate::panel_context::PanelEnv;
use crate::shell_mod::{CMD_WORKSPACE, command_id};
use crate::shortcuts::{plain, press_of};
use crate::strings::define_texts;
use crate::theme::{Theme, Themes};
use crate::{Preferences, RemotePreferences, Strings, ThemeChoice, labels};
use themes::Appearance;

#[cfg(test)]
mod tests;
mod themes;

define_texts! {
    pub(crate) enum PrefsText {
        Title => "prefs.title" = "Preferences",
        Appearance => "prefs.appearance" = "Appearance",
        Keyboard => "prefs.keyboard" = "Shortcuts",
        Slicing => "prefs.slicing" = "Slicing",
        AutoSlice => "prefs.auto_slice" = "Auto slice",
        AutoSliceHelp => "prefs.auto_slice_help" = "Slices when Preview opens and after each change.",
        Memory => "prefs.memory" = "Memory",
        RemoteControl => "prefs.remote" = "Outside control",
        ThemeSystem => "prefs.theme.system" = "System",
        ThemeLight => "prefs.theme.light" = "Light",
        ThemeDark => "prefs.theme.dark" = "Dark",
        CopyTheme => "prefs.theme.copy" = "Copy",
        CopyThemeName => "prefs.theme.copy_name" = "Copy theme",
        CopyThisName => "prefs.theme.copy_this_name" = "Copy this theme",
        Rename => "prefs.theme.rename" = "Rename",
        RenameName => "prefs.theme.rename_name" = "Rename theme",
        Delete => "prefs.theme.delete" = "Delete",
        DeleteName => "prefs.theme.delete_name" = "Delete theme",
        BuiltInColour => "prefs.theme.built_in_colour" = "A copy of this theme can be changed: press Copy.",
        CopyHelp => "prefs.theme.copy_help" = "Makes a theme of your own from this one. Only a theme of your own can be changed.",
        RenameHelp => "prefs.theme.rename_help" = "Gives this theme another name.",
        DeleteHelp => "prefs.theme.delete_help" = "Deletes this theme; its file goes to the recycle bin.",
        ResetAll => "prefs.theme.reset_all" = "Reset all",
        ResetAllName => "prefs.theme.reset_all_name" = "Reset all colours",
        ResetAllHelp => "prefs.theme.reset_all_help"
            = "Sets every colour back to that of the stock theme it started from.",
        /// Placeholders: `role`.
        RoleColour => "prefs.theme.role_colour" = "{role} colour",
        /// Placeholders: `role`.
        ResetRole => "prefs.theme.reset_role" = "Reset {role}",
        /// Placeholders: `surface`, `ratio`, `needed`.
        HardToRead => "prefs.theme.hard_to_read" = "Hard to read on {surface}: {ratio} of {needed}.",
        GroupWindow => "prefs.theme.group.window" = "Window",
        GroupGraph => "prefs.theme.group.graph" = "Graph",
        GroupView => "prefs.theme.group.view" = "3D view",
        GroupMarks => "prefs.theme.group.marks" = "Marks",
        GroupScales => "prefs.theme.group.scales" = "Scales",
        Filter => "prefs.filter" = "Filter commands",
        /// Placeholders: `command`, `option`.
        ChoiceName => "prefs.choice_name" = "{command}: {option}",
        ResetShortcuts => "prefs.reset_shortcuts" = "Reset all shortcuts",
        Conflict => "prefs.conflict" = "{chord} is the default of {kept} and of {dropped}. {kept} has it.",
        PressKeys => "prefs.press_keys" = "Press the new keys, or Escape to cancel.",
        KeyReserved => "prefs.key_reserved" = "Enter and Tab work the controls and cannot be shortcuts.",
        AlreadyUsed => "prefs.already_used" = "{chord} is used by {action}.",
        Replace => "prefs.replace" = "Replace",
        Cancel => "prefs.cancel" = "Cancel",
        RemoveShortcut => "prefs.remove_shortcut" = "Remove {chord} from {action}",
        /// Placeholders: `chord`, `place`.
        ShortcutLimited => "prefs.shortcut_limited" = "{chord} in {place}",
        AddShortcut => "prefs.add_shortcut" = "Add a key for {action}",
        AddShortcutFace => "prefs.add_shortcut_face" = "Add",
        LimitMemory => "prefs.limit_memory" = "Limit memory",
        LimitMemoryHelp => "prefs.limit_memory_help"
            = "The most memory used to keep finished results, so they need not be worked out again. Without a limit, a quarter of this computer's memory.",
        MemoryLimit => "prefs.memory_limit" = "Memory limit (GiB)",
        MemoryNote => "prefs.memory_note" = "Applies at the next start.",
        RemoteAllow => "prefs.remote_allow" = "Allow outside control",
        RemoteAllowHelp => "prefs.remote_allow_help" = "Programs on this computer can control Vulcan.",
        NoPort => "prefs.no_port" = "No port from {first} to {last} is free.",
        RemoteFailed => "prefs.remote_failed" = "Outside control could not start: {reason}",
        Address => "prefs.address" = "Address",
        CopyAddress => "prefs.copy_address" = "Copy address",
        AccessKey => "prefs.access_key" = "Access key",
        CopyKey => "prefs.copy_key" = "Copy",
        NewKey => "prefs.new_key" = "New access key",
        RemoteNote => "prefs.remote_note" = "A program that has the key can do everything you can do here.",
    }
}

/// The source of the interface id of the settings window.
pub(crate) const WINDOW_ID: &str = "preferences_window";

/// The width of the list of pages, in logical pixels.
const PAGE_LIST_WIDTH: f32 = 140.0;

/// The width and height of the area of one page, in logical pixels.
const PAGE_SIZE: [f32; 2] = [520.0, 440.0];

/// The bytes of one GiB.
const GIB: u64 = 1 << 30;

/// The limit a newly set memory limit starts from, in GiB.
const FIRST_LIMIT_GIB: u64 = 4;

/// The largest memory limit the field takes, in GiB.
const MAX_LIMIT_GIB: u64 = 4096;

/// A page of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    /// The colour theme.
    Appearance,
    /// The keyboard shortcuts.
    Keyboard,
    /// Slicing by itself.
    Slicing,
    /// The memory limit.
    Memory,
    /// Control by other programs; listed only when the program has a remote server.
    RemoteControl,
}

/// The pages in the order the list shows them, each with the text of its entry.
const PAGES: [(Page, PrefsText); 5] = [
    (Page::Appearance, PrefsText::Appearance),
    (Page::Keyboard, PrefsText::Keyboard),
    (Page::Slicing, PrefsText::Slicing),
    (Page::Memory, PrefsText::Memory),
    (Page::RemoteControl, PrefsText::RemoteControl),
];

/// One change the user made in the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PrefsChange {
    /// Use this theme.
    Theme(ThemeChoice),
    /// Run this theme command.
    Run {
        /// The command's id.
        command: &'static str,
        /// Its settings.
        params: ParamValues,
    },
    /// Ask for the settings of this theme command that are not given, then run it.
    Ask {
        /// The command's id.
        command: &'static str,
        /// The settings given.
        params: ParamValues,
    },
    /// Show these colours without writing the theme's file.
    Preview(Theme),
    /// Turn slicing by itself on or off.
    AutoSlice(bool),
    /// Keep results in at most this many bytes; `None` for the default.
    MemoryLimit(Option<u64>),
    /// Bind the chord to the action, taking the chord from any other action that has it.
    Bind {
        /// The chord.
        chord: KeyChord,
        /// The action the chord is to start.
        action: Action,
    },
    /// Remove the binding of the chord to the action.
    Unbind {
        /// The chord to free.
        chord: KeyChord,
        /// The action that has the chord.
        action: Action,
    },
    /// Put every shortcut back to its default.
    ResetKeymap,
    /// Turn remote control on or off.
    RemoteOn(bool),
    /// Put the access key on the system clipboard.
    CopyKey,
    /// Replace the access key with a new one.
    RenewKey,
}

/// What the remote-control page shows: the stored choices and the state of the server.
pub(crate) struct RemoteView<'a> {
    /// The stored choices and key.
    pub(crate) preferences: &'a RemotePreferences,
    /// The address the server listens on, while it runs.
    pub(crate) address: Option<SocketAddr>,
    /// Why the last start failed, when it did.
    pub(crate) error: Option<&'a RemoteServerError>,
}

/// What the user decided in one frame of the window.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct PrefsAnswer {
    /// The changes to apply and save, in the order made.
    pub(crate) changes: Vec<PrefsChange>,
    /// Whether the window is to close.
    pub(crate) close: bool,
}

/// A chord the user pressed that another action already has, waiting for the user to decide.
#[derive(Clone, Debug, PartialEq)]
struct Taken {
    /// The chord pressed.
    chord: KeyChord,
    /// The action it was to be given to.
    action: Action,
    /// The action that has it.
    other: Action,
}

/// The open settings window: the page shown and the state of the keyboard page.
pub(crate) struct PrefsWindow {
    /// The page shown.
    page: Page,
    /// The state of the appearance page.
    appearance: Appearance,
    /// The text the list of shortcuts is narrowed by.
    filter: String,
    /// The action whose new chord the next key press gives, while a chord is being captured.
    capture: Option<Action>,
    /// A chord pressed that another action has, until the user replaces or cancels.
    taken: Option<Taken>,
    /// Whether the last key pressed during the capture was one that activates a focused button
    /// and cannot be a shortcut.
    reserved: bool,
}

impl PrefsWindow {
    /// A window on the first page, with an empty filter and no capture.
    pub(crate) fn new() -> PrefsWindow {
        PrefsWindow {
            page: Page::Appearance,
            appearance: Appearance::default(),
            filter: String::new(),
            capture: None,
            taken: None,
            reserved: false,
        }
    }

    /// Ends any capture and drops any pending question about a taken chord.
    fn end_capture(&mut self) {
        self.capture = None;
        self.taken = None;
        self.reserved = false;
    }

    /// Draws the window over `ctx` and returns what the user decided.
    ///
    /// `preferences` are the stored preferences and `themes` the themes. `remote` is `None` when the program has no
    /// remote server, and then the window has no page for it. While a chord is being captured,
    /// the first key press that makes a chord is taken from the frame's input: Escape cancels the
    /// capture, Enter and Tab are refused, a chord nothing has is bound at once (Space included),
    /// and a chord another action has waits for the user's answer. Otherwise Escape closes the
    /// window when `escape_closes` is true.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        env: PanelEnv<'_>,
        preferences: &Preferences,
        themes: &Themes,
        remote: Option<RemoteView<'_>>,
        escape_closes: bool,
    ) -> PrefsAnswer {
        let mut answer = PrefsAnswer::default();
        if self.capture.is_some() {
            self.read_capture(ctx, env, &mut answer);
        } else if escape_closes
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            answer.close = true;
            return answer;
        }
        let mut open = true;
        let page_before = self.page;
        egui::Window::new(env.strings.text(PrefsText::Title))
            .id(egui::Id::unique(WINDOW_ID))
            .open(&mut open)
            .collapsible(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(PAGE_LIST_WIDTH);
                        for (page, text) in PAGES {
                            if page == Page::RemoteControl && remote.is_none() {
                                continue;
                            }
                            let text = env.strings.text(text);
                            ui.selectable_value(&mut self.page, page, text);
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_min_size(egui::vec2(PAGE_SIZE[0], PAGE_SIZE[1]));
                        match self.page {
                            Page::Appearance => {
                                let chosen = &preferences.theme;
                                let strings = env.strings;
                                self.appearance
                                    .show(ui, strings, chosen, themes, &mut answer);
                            }
                            Page::Keyboard => self.keyboard(ui, env, &mut answer),
                            Page::Slicing => {
                                let on = preferences.auto_slice;
                                slicing(ui, env.strings, on, &mut answer);
                            }
                            Page::Memory => {
                                let limit = preferences.memory_limit_bytes;
                                memory(ui, env.strings, limit, &mut answer);
                            }
                            Page::RemoteControl => {
                                if let Some(view) = &remote {
                                    remote_control(ui, env.strings, view, &mut answer);
                                }
                            }
                        }
                    });
                });
            });
        // A capture lives on the keyboard page only: elsewhere it would suspend the shortcuts
        // and bind a key with nothing on screen saying so.
        if self.page != page_before {
            self.end_capture();
        }
        answer.close |= !open;
        answer
    }

    /// Takes the first key press of the frame that makes a chord, and acts on it.
    fn read_capture(&mut self, ctx: &egui::Context, env: PanelEnv<'_>, answer: &mut PrefsAnswer) {
        let platform = env.platform;
        let pressed = ctx.input_mut(|input| {
            let at = input
                .events
                .iter()
                .position(|event| press_of(event, platform).is_some())?;
            press_of(&input.events.remove(at), platform)
        });
        let Some(chord) = pressed else {
            return;
        };
        if chord == plain(Key::Escape) {
            self.end_capture();
            return;
        }
        // Enter and Tab move between and press the focused controls, so binding them would break
        // keyboard use of every control; the capture refuses them and keeps waiting. Space is a
        // chord like any other: the shortcut dispatch leaves a plain Space to a focused widget.
        let reserved = [Key::Enter, Key::Tab];
        if reserved.into_iter().any(|key| chord == plain(key)) {
            self.reserved = true;
            return;
        }
        let Some(action) = self.capture.take() else {
            return;
        };
        self.reserved = false;
        let keymap = env.session().keymap();
        match keymap.clash(&chord, &action) {
            None if keymap.chords_for(&action).contains(&chord) => {}
            None => answer.changes.push(PrefsChange::Bind { chord, action }),
            Some(other) => {
                self.taken = Some(Taken {
                    chord,
                    action,
                    other: other.clone(),
                });
            }
        }
    }

    /// The keyboard page: the filter, the conflicts of the default shortcuts, the state of a
    /// capture, and one row for each command and tool.
    fn keyboard(&mut self, ui: &mut egui::Ui, env: PanelEnv<'_>, answer: &mut PrefsAnswer) {
        let strings = env.strings;
        let registry = env.session().registry();
        // A choice is named after its command too: an option label alone can read like a command.
        let name = |action: &Action| {
            let text = labels::action_text(strings, registry, env.toggles, action);
            let Action::Choice { command, .. } = action else {
                return text;
            };
            let command = labels::command_name(strings, registry, env.toggles, command);
            let args = [("command", command.as_str()), ("option", text.as_str())];
            strings.format(PrefsText::ChoiceName, &args)
        };
        ui.horizontal(|ui| {
            let filter_name = strings.text(PrefsText::Filter);
            let field = egui::TextEdit::singleline(&mut self.filter)
                .hint_text(filter_name)
                .desired_width(200.0);
            ui.add(field).accessible_name(filter_name);
            if ui.button(strings.text(PrefsText::ResetShortcuts)).clicked() {
                self.end_capture();
                answer.changes.push(PrefsChange::ResetKeymap);
            }
        });
        for conflict in env.session().keymap_conflicts() {
            let chord = conflict.chord.label(env.platform);
            let (kept, dropped) = (name(&conflict.kept), name(&conflict.dropped));
            let args = [
                ("chord", chord.as_str()),
                ("kept", kept.as_str()),
                ("dropped", dropped.as_str()),
            ];
            ui.label(strings.format(PrefsText::Conflict, &args));
        }
        if self.capture.is_some() {
            ui.label(strings.text(PrefsText::PressKeys));
            if self.reserved {
                ui.label(strings.text(PrefsText::KeyReserved));
            }
        }
        if let Some(taken) = self.taken.clone() {
            self.show_taken(ui, env, &taken, &name(&taken.other), answer);
        }
        let actions = registry
            .commands()
            .filter(|def| !def.internal)
            .flat_map(|def| {
                // A command whose one setting is a choice takes a key for each option.
                let options = match def.params.defs() {
                    [
                        ParamDef {
                            ty: ParamType::Choice { options },
                            ..
                        },
                    ] => options.as_slice(),
                    _ => &[],
                };
                let choices = options.iter().map(|option| Action::Choice {
                    command: def.id.clone(),
                    option: option.id.clone(),
                });
                std::iter::once(Action::Command(def.id.clone())).chain(choices)
            });
        let wanted = self.filter.to_lowercase();
        let rows: Vec<(Action, String)> = actions
            .map(|action| {
                let label = name(&action);
                (action, label)
            })
            .filter(|(_, label)| label.to_lowercase().contains(&wanted))
            .collect();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("shortcut_rows")
                    .num_columns(3)
                    .show(ui, |ui| {
                        for (action, label) in &rows {
                            self.shortcut_row(ui, env, action, label, answer);
                            ui.end_row();
                        }
                    });
            });
    }

    /// The question about a chord another action has: the line that says so, and the buttons
    /// that replace the binding or leave it.
    fn show_taken(
        &mut self,
        ui: &mut egui::Ui,
        env: PanelEnv<'_>,
        taken: &Taken,
        other_name: &str,
        answer: &mut PrefsAnswer,
    ) {
        let strings = env.strings;
        let chord = taken.chord.label(env.platform);
        let args = [("chord", chord.as_str()), ("action", other_name)];
        ui.horizontal(|ui| {
            ui.label(strings.format(PrefsText::AlreadyUsed, &args));
            if ui.button(strings.text(PrefsText::Replace)).clicked() {
                answer.changes.push(PrefsChange::Bind {
                    chord: taken.chord,
                    action: taken.action.clone(),
                });
                self.taken = None;
            }
            if ui.button(strings.text(PrefsText::Cancel)).clicked() {
                self.taken = None;
            }
        });
    }

    /// The row of `action`, named `label`: its name, a button for each chord that removes the
    /// chord, and a button that starts the capture of a new chord.
    fn shortcut_row(
        &mut self,
        ui: &mut egui::Ui,
        env: PanelEnv<'_>,
        action: &Action,
        label: &str,
        answer: &mut PrefsAnswer,
    ) {
        let strings = env.strings;
        ui.label(label);
        let limit = env.session().keymap().limit_of(action);
        let place = limit.map(|limit| limit_name(env.session().registry(), limit));
        ui.horizontal(|ui| {
            for chord in env.session().keymap().chords_for(action) {
                let shown = chord.label(env.platform);
                let args = [("chord", shown.as_str()), ("action", label)];
                let remove = strings.format(PrefsText::RemoveShortcut, &args);
                // A limited chord shows where it works on its face; every chord is named by its
                // removal.
                let face = match &place {
                    Some(place) => {
                        let args = [("chord", shown.as_str()), ("place", place.as_str())];
                        strings.format(PrefsText::ShortcutLimited, &args)
                    }
                    None => shown.clone(),
                };
                let button = ui.button(face).accessible_name(&remove);
                if button.on_hover_text(&remove).clicked() {
                    answer.changes.push(PrefsChange::Unbind {
                        chord,
                        action: action.clone(),
                    });
                }
            }
        });
        let add = strings.format(PrefsText::AddShortcut, &[("action", label)]);
        let face = strings.text(PrefsText::AddShortcutFace);
        let button = ui.button(face).accessible_name(&add);
        if button.on_hover_text(&add).clicked() {
            self.end_capture();
            self.capture = Some(action.clone());
        }
    }
}

/// The name of the panel or workspace of `limit`: the panel's label, or the label of the
/// workspace command's choice.
fn limit_name(registry: &Registry, limit: &KeyLimit) -> String {
    match limit {
        KeyLimit::Panel(id) => match registry.panel(id) {
            Some(def) => def.label.clone(),
            None => id.to_string(),
        },
        KeyLimit::Workspace(key) => {
            let command = registry.command(&command_id(CMD_WORKSPACE));
            let defs = command.into_iter().flat_map(|def| def.params.defs());
            let mut options = defs
                .filter_map(|def| match &def.ty {
                    ParamType::Choice { options } => Some(options),
                    _ => None,
                })
                .flatten();
            let option = options.find(|option| option.id == *key);
            option.map_or_else(|| key.clone(), |option| option.label.clone())
        }
    }
}

/// The slicing page: whether Preview slices by itself.
fn slicing(ui: &mut egui::Ui, strings: &Strings, on: bool, answer: &mut PrefsAnswer) {
    let mut set = on;
    ui.checkbox(&mut set, strings.text(PrefsText::AutoSlice))
        .on_hover_text(strings.text(PrefsText::AutoSliceHelp));
    if set != on {
        answer.changes.push(PrefsChange::AutoSlice(set));
    }
}

/// The memory page: whether a limit is set, and the limit in whole GiB.
fn memory(ui: &mut egui::Ui, strings: &Strings, limit: Option<u64>, answer: &mut PrefsAnswer) {
    let mut set = limit.is_some();
    ui.checkbox(&mut set, strings.text(PrefsText::LimitMemory))
        .on_hover_text(strings.text(PrefsText::LimitMemoryHelp));
    if set != limit.is_some() {
        let first = set.then_some(FIRST_LIMIT_GIB * GIB);
        answer.changes.push(PrefsChange::MemoryLimit(first));
    }
    if let Some(bytes) = limit {
        let shown = bytes.div_ceil(GIB);
        let mut gib = shown;
        ui.horizontal(|ui| {
            let name = strings.text(PrefsText::MemoryLimit);
            let label = ui.label(name);
            let drag = egui::DragValue::new(&mut gib).range(1..=MAX_LIMIT_GIB);
            let help = strings.text(PrefsText::MemoryNote);
            ui.add(drag).labelled_by(label.id).on_hover_text(help);
        });
        if gib != shown {
            answer
                .changes
                .push(PrefsChange::MemoryLimit(Some(gib * GIB)));
        }
    }
}

/// The remote-control page: the switch, the reason the last start failed, the address a caller
/// connects to with its copy button while the server runs, the access key with its buttons, and
/// what the key allows.
fn remote_control(
    ui: &mut egui::Ui,
    strings: &Strings,
    view: &RemoteView<'_>,
    answer: &mut PrefsAnswer,
) {
    let stored = view.preferences;
    let mut on = stored.on;
    ui.checkbox(&mut on, strings.text(PrefsText::RemoteAllow))
        .on_hover_text(strings.text(PrefsText::RemoteAllowHelp));
    if on != stored.on {
        answer.changes.push(PrefsChange::RemoteOn(on));
    }
    if let Some(error) = view.error {
        let text = match error {
            RemoteServerError::NoFreePort { first, last } => {
                let (first, last) = (first.to_string(), last.to_string());
                let args = [("first", first.as_str()), ("last", last.as_str())];
                strings.format(PrefsText::NoPort, &args)
            }
            RemoteServerError::Failed(reason) => {
                strings.format(PrefsText::RemoteFailed, &[("reason", reason.as_str())])
            }
        };
        ui.colored_label(ui.visuals().error_fg_color, text);
    }
    if let Some(address) = view.address {
        let url = endpoint_url(address);
        ui.horizontal_wrapped(|ui| {
            ui.label(strings.text(PrefsText::Address));
            ui.add(egui::Label::new(egui::RichText::new(&url).monospace()).selectable(true));
        });
        // The shell takes the copy shortcut for the selected objects, so text selected here is
        // copied with a button.
        if ui.button(strings.text(PrefsText::CopyAddress)).clicked() {
            ui.ctx().copy_text(url);
        }
    }
    if let Some(key) = &stored.key {
        ui.horizontal_wrapped(|ui| {
            ui.label(strings.text(PrefsText::AccessKey));
            ui.add(egui::Label::new(egui::RichText::new(key).monospace()).selectable(true));
        });
        ui.horizontal(|ui| {
            if ui.button(strings.text(PrefsText::CopyKey)).clicked() {
                answer.changes.push(PrefsChange::CopyKey);
            }
            if ui.button(strings.text(PrefsText::NewKey)).clicked() {
                answer.changes.push(PrefsChange::RenewKey);
            }
        });
    }
    ui.label(strings.text(PrefsText::RemoteNote));
}
