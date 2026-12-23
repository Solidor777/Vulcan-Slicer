// SPDX-License-Identifier: GPL-3.0-only
//! The window over one engine: the menu bar, the docked panels, the status bar, the dialogs, and
//! the application's run loop.
//!
//! The window owns the engine and pumps it each frame. Panels and menus queue what they ask for,
//! and the window applies it after drawing. A call from outside goes to the engine first, and the
//! window answers what comes back.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use eframe::egui_wgpu::RenderState;
use vulcan_cmd::control::server::{RemoteServer, RemoteServerError};
use vulcan_cmd::control::{ControlHandle, ControlRequest, PendingCall, control_channel};
use vulcan_cmd::engine::{Engine, EngineConfig, EngineError, Ran};
use vulcan_cmd::{
    Action, CommandError, CommandId, InterfaceSettings, JobId, JobState, Key, Keymap, Mod, PanelId,
    Platform,
};
use vulcan_graph::{ChoiceOption, ParamName, ParamType, ParamValues, Value};
use vulcan_task::PoolConfig;

use crate::button_row;
use crate::control::{Driver, Service, wake};
use crate::dirs::AppDirs;
use crate::dock::{Dock, LAYOUTS_FILE, Slots};
use crate::frame_pacer::{FramePacer, frame_interval};
use crate::gpu::{self, GpuHealth};
use crate::icons::install_fonts;
use crate::invoke::{
    FileDialogs, PICK_POLL, ParamPrompt, PendingPick, PickInFlight, PromptAnswer, PromptEnv,
    add_save_extensions, start_pick,
};
use crate::menu::{MenuBar, choice_effect, open_recent_effect};
use crate::palette::{Palette, PaletteAction, PaletteAnswer, entries};
use crate::panel_context::{PanelEffect, PanelEnv};
use crate::prefs::{self, KeymapOverrides, PREFERENCES_FILE, PREFERENCES_TAG, Preferences};
use crate::prefs_window::{PrefsChange, PrefsWindow, RemoteView};
use crate::recovery_ui::{
    DialogAnswer, Offer, RECENT_FILE, RECENT_TAG, RecentFiles, RecoveryDialog, recent_from_json,
    recent_to_json, show_dialog,
};
use crate::settings_file::{SETTINGS_VERSION, SettingsFile, SettingsLoad};
use crate::shell_mod::{self, Bus, WindowRequest};
use crate::shell_ui_mod::ShellUiMod;
use crate::shortcuts::{plain, press_of, take_escape_claim};
use crate::slots::SlotState;
use crate::status::{self, file_title};
use crate::strings::define_texts;
use crate::theme::apply_theme;
use crate::{
    GraphUiMod, ListsUiMod, Strings, Text, UiMod, UiRegistry, UiRegistryError, View3dUiMod,
};

#[cfg(test)]
mod tests;

define_texts! {
    enum ShellText {
        /// Placeholders: `path`.
        SettingsUnusable => "shell.settings_unusable" = "{path} could not be read, so the defaults are used.",
        /// Placeholders: `name`.
        RecentMissing => "shell.recent_missing" = "{name} is no longer there, so it is off the list of recent projects.",
        UnsavedTitle => "shell.unsaved_title" = "Unsaved changes",
        /// Placeholders: `name`.
        UnsavedLead => "shell.unsaved_lead" = "Save the changes to {name}?",
        Save => "shell.unsaved_save" = "Save",
        Discard => "shell.unsaved_discard" = "Don't save",
        Cancel => "shell.unsaved_cancel" = "Cancel",
        /// Placeholders: `address`.
        RemoteOn => "shell.remote_on" = "Remote control on at {address}",
        /// Placeholders: `address`.
        RemoteCaller => "shell.remote_caller" = "A program is connected at {address}",
    }
}

/// The inner size a new window opens with, logical pixels.
const WINDOW_SIZE: [f32; 2] = [1280.0, 800.0];

/// The window's icon.
const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon/vulcan-slicer-256.png");

/// How long after a program's last call the status bar says that one is connected.
const CALLER_SHOWN: Duration = Duration::from_secs(30);

const CMD_OPEN: &str = "file.open";
const CMD_SAVE: &str = "file.save";
const CMD_SAVE_AS: &str = "file.save_as";
const CMD_IMPORT: &str = "file.import_stl";
const CMD_TOOL: &str = "view.tool";

/// The panel that draws the 3D view, which imports the files dropped on it.
const VIEW_PANEL: &str = "view.view3d";

/// Why the shell could not start or its window could not run.
#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    /// The engine could not start.
    #[error("{0}")]
    Engine(#[from] EngineError),
    /// The interface mods do not fit together.
    #[error("{0}")]
    UiRegistry(#[from] UiRegistryError),
    /// The window could not open or its event loop failed.
    #[error("the window could not open: {0}")]
    Window(String),
}

/// What the shell starts with.
pub struct ShellConfig {
    dirs: AppDirs,
    mods: Vec<Box<dyn Mod>>,
    ui_mods: Vec<Box<dyn UiMod>>,
    file_dialogs: Option<Box<dyn FileDialogs>>,
    remote_server: Option<Box<dyn RemoteServer>>,
}

impl ShellConfig {
    /// A configuration with the built-in mods only, no file pickers and no remote server.
    pub fn new(dirs: AppDirs) -> ShellConfig {
        ShellConfig {
            dirs,
            mods: Vec::new(),
            ui_mods: Vec::new(),
            file_dialogs: None,
            remote_server: None,
        }
    }

    /// Adds an engine mod.
    pub fn with_mod(mut self, a_mod: Box<dyn Mod>) -> ShellConfig {
        self.mods.push(a_mod);
        self
    }

    /// Adds an interface mod.
    pub fn with_ui_mod(mut self, a_mod: Box<dyn UiMod>) -> ShellConfig {
        self.ui_mods.push(a_mod);
        self
    }

    /// Sets the system file pickers.
    pub fn with_file_dialogs(mut self, dialogs: Box<dyn FileDialogs>) -> ShellConfig {
        self.file_dialogs = Some(dialogs);
        self
    }

    /// Sets the server that lets another program control the window.
    pub fn with_remote_server(mut self, server: Box<dyn RemoteServer>) -> ShellConfig {
        self.remote_server = Some(server);
        self
    }
}

/// The remote server and what the settings page shows about it.
struct Remote {
    server: Box<dyn RemoteServer>,
    /// The address the server listens on, while it runs.
    address: Option<SocketAddr>,
    /// Why the last start failed, until a start succeeds.
    error: Option<RemoteServerError>,
}

/// What waits for the answer to the question about unsaved changes.
enum Then {
    /// Closing the window.
    Close,
    /// A command that would replace the project.
    Run {
        command: CommandId,
        params: ParamValues,
    },
}

/// Where the question about unsaved changes stands.
enum Closing {
    /// The dialog is open.
    Asking(Then),
    /// The save picker is open for a project with no file.
    Picking(PendingPick, Then),
    /// The save runs.
    Saving(JobId, Then),
}

/// A file picker a command waits on.
enum Picking {
    One(PickInFlight),
    /// The files to import.
    Many(PendingPick<Vec<PathBuf>>),
}

/// What the panels read, apart from what the window changes while it draws them.
struct Core {
    engine: Engine,
    strings: Strings,
    preferences: Preferences,
    toggles: BTreeMap<CommandId, PanelId>,
    interface: InterfaceSettings,
    slots: SlotState,
    recent: RecentFiles,
    platform: Platform,
    gpu: GpuHealth,
    render_state: Option<RenderState>,
}

impl Core {
    fn env(&self, keys_blocked: bool) -> PanelEnv<'_> {
        PanelEnv {
            engine: &self.engine,
            strings: &self.strings,
            navigation: &self.preferences.navigation,
            toggles: &self.toggles,
            platform: self.platform,
            gpu: self
                .render_state
                .as_ref()
                .filter(|_| self.gpu.is_available()),
            keys_blocked,
            interface: &self.interface,
            slots: &self.slots,
            recent: self.recent.paths(),
        }
    }
}

/// The window's state over one engine.
pub struct ShellApp {
    core: Core,
    ui_registry: UiRegistry,
    dock: Dock,
    bus: Bus,
    preferences_file: SettingsFile,
    recent_file: SettingsFile,
    /// The project's file in the last frame, which tells an open or a save.
    seen_path: Option<PathBuf>,
    palette: Option<Palette>,
    settings: Option<PrefsWindow>,
    prompt: Option<ParamPrompt>,
    picking: Option<Picking>,
    recovery: Option<RecoveryDialog>,
    closing: Option<Closing>,
    /// The status bar's message.
    message: Option<String>,
    /// The failed jobs already told in the status bar.
    told: BTreeSet<JobId>,
    /// The tool of the 3D view.
    tool: String,
    dialogs: Option<Box<dyn FileDialogs>>,
    control: ControlHandle,
    driver: Driver,
    service: Service,
    remote: Option<Remote>,
    /// Whether the first frame has set up fonts, colours and wakers.
    ready: bool,
    should_close: bool,
}

impl ShellApp {
    /// A window over a new engine with the built-in mods and those of `config`.
    pub fn new(config: ShellConfig) -> Result<ShellApp, ShellError> {
        let path = config.dirs.config.join(PREFERENCES_FILE);
        let mut preferences_file = SettingsFile::new(path, PREFERENCES_TAG, SETTINGS_VERSION);
        let (preferences, unusable) = match preferences_file.load(prefs::from_json) {
            SettingsLoad::Missing => (Preferences::default(), false),
            SettingsLoad::Loaded(preferences) => (preferences, false),
            SettingsLoad::Unusable { .. } => (Preferences::default(), true),
        };

        let bus = Bus::default();
        let view = View3dUiMod::default();
        let mut mods: Vec<Box<dyn Mod>> = vec![Box::new(ListsUiMod), Box::new(view.clone())];
        mods.extend(shell_mod::window_mods(&bus));
        #[cfg(feature = "profile")]
        mods.push(Box::new(crate::ProfilerUiMod));
        mods.extend(config.mods);
        let mut engine = Engine::new(EngineConfig {
            data: config.dirs.data.clone(),
            pool: PoolConfig::default(),
            memory_limit_bytes: preferences.memory_limit_bytes,
            mods,
            steps: Vec::new(),
        })?;
        let registry = Arc::clone(engine.session().registry());
        preferences.keymap.apply(engine.keymap_mut(), &registry);
        let strings = Strings::new(Arc::clone(engine.session().registry()));

        let mut ui_mods: Vec<&dyn UiMod> = vec![&ShellUiMod, &ListsUiMod, &view, &GraphUiMod];
        #[cfg(feature = "profile")]
        ui_mods.push(&crate::ProfilerUiMod);
        ui_mods.extend(config.ui_mods.iter().map(|a_mod| a_mod.as_ref()));
        let (control, queue) = control_channel();
        let ui_registry =
            UiRegistry::build_with_control(engine.session().registry(), &ui_mods, control.clone())?;

        let layouts = config.dirs.config.join(LAYOUTS_FILE);
        let (dock, mut messages) = Dock::load(layouts, default_slots(), &strings);
        if unusable {
            let path = preferences_file.path().display().to_string();
            messages.push(strings.format(ShellText::SettingsUnusable, &[("path", &path)]));
        }
        let mut recent_file = SettingsFile::new(
            config.dirs.data.join(RECENT_FILE),
            RECENT_TAG,
            SETTINGS_VERSION,
        );
        let recent = match recent_file.load(recent_from_json) {
            SettingsLoad::Loaded(recent) => recent,
            SettingsLoad::Missing => RecentFiles::from_paths(Vec::new()),
            SettingsLoad::Unusable { .. } => {
                let path = recent_file.path().display().to_string();
                messages.push(strings.format(ShellText::SettingsUnusable, &[("path", &path)]));
                RecentFiles::from_paths(Vec::new())
            }
        };
        let offers: Vec<Offer> = engine.crashed().iter().map(Offer::of).collect();
        let recovery = (!offers.is_empty()).then(|| RecoveryDialog::new(offers));
        let remote = config.remote_server.map(|server| Remote {
            server,
            address: None,
            error: None,
        });

        let mut app = ShellApp {
            core: Core {
                engine,
                strings,
                preferences,
                toggles: shell_mod::toggles().collect(),
                interface: InterfaceSettings::new(1.0),
                slots: SlotState::default(),
                recent,
                platform: Platform::current(),
                gpu: GpuHealth::unavailable(),
                render_state: None,
            },
            ui_registry,
            dock,
            bus,
            preferences_file,
            recent_file,
            seen_path: None,
            palette: None,
            settings: None,
            prompt: None,
            picking: None,
            recovery,
            closing: None,
            message: (!messages.is_empty()).then(|| messages.join(" ")),
            told: BTreeSet::new(),
            tool: "select".to_owned(),
            dialogs: config.file_dialogs,
            control,
            driver: Driver::new(queue),
            service: Service::default(),
            remote,
            ready: false,
            should_close: false,
        };
        app.start_remote_at_launch();
        Ok(app)
    }

    /// Draws one frame of the window into `ui` and carries out what was asked for.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // Fonts set in a frame are usable from the next one.
        if !std::mem::replace(&mut self.ready, true) {
            install_fonts(&ctx);
            apply_theme(&ctx, self.core.preferences.theme);
            let waker = ctx.clone();
            self.core.engine.set_waker(move || wake(&waker));
            ctx.request_repaint();
            return;
        }
        self.core.engine.pump();
        self.serve_control(&ctx);
        self.finish_pick(&ctx);
        self.finish_save(&ctx);
        self.ask_before_closing(&ctx);
        self.take_dropped_files(&ctx);
        self.dispatch_shortcuts(&ctx);

        let mut effects = Vec::new();
        self.draw(ui, &mut effects);
        self.draw_windows(&ctx, &mut effects);
        for effect in effects {
            self.apply(effect);
        }
        self.take_requests();
        self.tell_failed_jobs();
        self.note_project_file();
    }

    /// The open project, the selection and the registry.
    pub fn session(&self) -> &vulcan_cmd::Session {
        self.core.engine.session()
    }

    /// The texts of the interface.
    pub fn strings(&self) -> &Strings {
        &self.core.strings
    }

    /// The user's preferences.
    pub fn preferences(&self) -> &Preferences {
        &self.core.preferences
    }

    /// Whether the window is to close now.
    pub fn should_close(&self) -> bool {
        self.should_close
    }

    /// The sending side of the control channel.
    #[cfg(test)]
    pub(crate) fn control(&self) -> ControlHandle {
        self.control.clone()
    }

    /// Keeps the window drawing while a control call waits, which a hidden window does only when
    /// asked each time.
    pub fn keep_control_awake(&mut self, ctx: &egui::Context) {
        self.driver.attach(ctx);
        if self.driver.busy() || self.service.busy() {
            wake(ctx);
        }
    }

    /// The panes between the menu bar and the status bar.
    pub(crate) fn dock(&self) -> &Dock {
        &self.dock
    }

    /// The tools of the 3D view.
    pub(crate) fn tools(&self) -> Vec<ChoiceOption> {
        let id = CommandId::parse(CMD_TOOL).expect("a built-in command id is valid");
        let def = self.session().registry().command(&id);
        let types = def.into_iter().flat_map(|def| def.params.defs());
        types
            .filter_map(|def| match &def.ty {
                ParamType::Choice { options } => Some(options.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// The id of the tool that is on.
    pub(crate) fn tool(&self) -> &str {
        &self.tool
    }

    /// Turns on the tool with the id `tool`.
    pub(crate) fn choose_tool(
        &mut self,
        tool: &str,
    ) -> Result<(), vulcan_cmd::control::ControlError> {
        let id = CommandId::parse(CMD_TOOL).expect("a built-in command id is valid");
        let name = ParamName::new("tool").expect("a built-in name is valid");
        let params = ParamValues::from([(name, Value::Choice(tool.to_owned()))]);
        self.core.engine.run(&id, &params, None).map_err(|error| {
            let text = self.core.strings.message(&error.message());
            vulcan_cmd::control::ControlError::Refused(text)
        })?;
        self.tool = tool.to_owned();
        Ok(())
    }

    /// Takes the control calls that arrived: simulated input goes to the driver, the engine
    /// answers what needs no window, and the window answers the rest.
    fn serve_control(&mut self, ctx: &egui::Context) {
        self.driver
            .serve(ctx, &self.core.strings, self.service.busy());
        let mut rest = Vec::new();
        for (request, on_reply) in self.driver.take_app_calls() {
            if let ControlRequest::RunCommand { command, params } = &request {
                self.note_tool(command, params);
            }
            if let Some(call) = self.core.engine.answer(PendingCall { request, on_reply }) {
                rest.push((call.request, call.on_reply));
            }
        }
        self.take_requests();
        let mut service = std::mem::take(&mut self.service);
        service.serve(ctx, self, rest);
        self.service = service;
    }

    /// Notes the tool a run of `command` with `params` turns on.
    fn note_tool(&mut self, command: &CommandId, params: &ParamValues) {
        if command.to_string() != CMD_TOOL {
            return;
        }
        let chosen = params.values().find_map(|value| match value {
            Value::Choice(tool) => Some(tool.clone()),
            _ => None,
        });
        if let Some(tool) = chosen
            && self.tools().iter().any(|known| known.id == tool)
        {
            self.tool = tool;
        }
    }

    /// Carries out what the window's own commands asked for.
    fn take_requests(&mut self) {
        for request in self.bus.take() {
            match request {
                WindowRequest::Show(workspace) => self.dock.show_workspace(workspace),
                WindowRequest::ResetLayout => self.dock.reset(),
                WindowRequest::Toggle(panel) => {
                    self.dock.toggle(&panel);
                }
                WindowRequest::FocusNext => self.dock.focus_next(),
                WindowRequest::Find => self.palette = Some(Palette::new()),
                WindowRequest::Settings => self.settings = Some(PrefsWindow::new()),
            }
        }
    }

    fn apply(&mut self, effect: PanelEffect) {
        match effect {
            PanelEffect::Run {
                command,
                params,
                gesture,
            } => {
                if command.to_string() == CMD_OPEN && self.drop_missing(&params) {
                    return;
                }
                self.run(command, params, gesture);
            }
            PanelEffect::Invoke(command) => self.invoke(&command),
            PanelEffect::CancelGesture(gesture) => {
                self.core.engine.cancel_gesture(gesture);
            }
            PanelEffect::CancelJob(id) => {
                self.core.engine.cancel_job(id);
            }
        }
    }

    /// Takes a recent project whose file is gone off the list and says so. True when it did.
    fn drop_missing(&mut self, params: &ParamValues) -> bool {
        let path = params.values().find_map(|value| match value {
            Value::Path(path) => Some(path.clone()),
            _ => None,
        });
        let Some(path) =
            path.filter(|path| !path.exists() && self.core.recent.paths().contains(path))
        else {
            return false;
        };
        self.core.recent.remove(&path);
        self.save_recent();
        let name = file_title(&self.core.strings, Some(&path));
        let text = self
            .core
            .strings
            .format(ShellText::RecentMissing, &[("name", &name)]);
        self.message = Some(text);
        true
    }

    /// Runs `command`. A command that would lose changes asks about them first, and a save of a
    /// project with no file asks where to write it.
    fn run(
        &mut self,
        command: CommandId,
        params: ParamValues,
        gesture: Option<vulcan_graph::GestureId>,
    ) {
        match self.core.engine.run(&command, &params, gesture) {
            Ok(_) => {
                self.message = None;
                self.core.slots.ran(&command, &self.ui_registry);
                self.note_tool(&command, &params);
            }
            Err(CommandError::UnsavedChanges) => {
                self.closing = Some(Closing::Asking(Then::Run { command, params }));
            }
            Err(CommandError::NoPath) if command.to_string() == CMD_SAVE => {
                let save_as =
                    CommandId::parse(CMD_SAVE_AS).expect("a built-in command id is valid");
                self.invoke(&save_as);
            }
            Err(error) => self.message = Some(self.core.strings.message(&error.message())),
        }
    }

    /// Runs `command` as its menu entry does: what it lacks is asked for first.
    fn invoke(&mut self, command: &CommandId) {
        let session = self.core.engine.session();
        let Some(def) = session.registry().command(command).cloned() else {
            return;
        };
        if let Some(reason) = session.disabled_reason(command) {
            self.message = Some(self.core.strings.message(&reason));
            return;
        }
        let title = def.label.clone();
        if command.to_string() == CMD_IMPORT
            && let Some(dialogs) = &self.dialogs
        {
            let pick = dialogs.pick_open_many(&title, &["stl".to_owned()]);
            self.picking = Some(Picking::Many(pick));
            return;
        }
        if let Some(prompt) = def.prompt {
            match prompt(session) {
                Some(layout) => {
                    self.prompt = Some(ParamPrompt::laid_out(&def, title, &layout));
                }
                None => self.run(command.clone(), ParamValues::new(), None),
            }
            return;
        }
        let mut missing = def.params.defs().iter().filter(|def| def.default.is_none());
        let (first, more) = (missing.next(), missing.next());
        let Some(first) = first else {
            self.run(command.clone(), ParamValues::new(), None);
            return;
        };
        if more.is_none()
            && let Some(dialogs) = &self.dialogs
            && let Some(pick) = start_pick(
                dialogs.as_ref(),
                &title,
                &first.ty,
                &self.core.strings,
                session,
            )
        {
            self.picking = Some(Picking::One(PickInFlight {
                pick,
                command: command.clone(),
                param: first.name.clone(),
            }));
            return;
        }
        let mut prompt = ParamPrompt::new(&def, title);
        if let Some(start) = def.start {
            for (name, value) in start(session, &self.core.interface) {
                prompt.start_with(&name, value);
            }
        }
        self.prompt = Some(prompt);
    }

    /// Runs the command of a file picker that has answered.
    fn finish_pick(&mut self, ctx: &egui::Context) {
        match self.picking.take() {
            None => {}
            Some(Picking::One(one)) => match one.pick.poll() {
                Poll::Pending => {
                    ctx.request_repaint_after(PICK_POLL);
                    self.picking = Some(Picking::One(one));
                }
                Poll::Ready(Some(path)) => {
                    let mut params = ParamValues::from([(one.param, Value::Path(path))]);
                    let registry = self.core.engine.session().registry();
                    if let Some(def) = registry.command(&one.command) {
                        add_save_extensions(&def.params, &mut params);
                    }
                    self.run(one.command, params, None);
                }
                Poll::Ready(None) => {}
            },
            Some(Picking::Many(pick)) => match pick.poll() {
                Poll::Pending => {
                    ctx.request_repaint_after(PICK_POLL);
                    self.picking = Some(Picking::Many(pick));
                }
                Poll::Ready(Some(paths)) => self.import(paths),
                Poll::Ready(None) => {}
            },
        }
    }

    fn import(&mut self, paths: Vec<PathBuf>) {
        let command = CommandId::parse(CMD_IMPORT).expect("a built-in command id is valid");
        let name = ParamName::new("paths").expect("a built-in name is valid");
        let paths = Value::List(paths.into_iter().map(Value::Path).collect());
        self.run(command, ParamValues::from([(name, paths)]), None);
    }

    /// Opens a dropped project, and imports dropped STL files while no 3D view shows, which
    /// would take them itself.
    fn take_dropped_files(&mut self, ctx: &egui::Context) {
        let paths: Vec<PathBuf> = ctx.input(|input| {
            let files = input.raw.dropped_files.iter();
            files.map(|file| file.path().to_path_buf()).collect()
        });
        let has = |path: &Path, wanted: &str| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(wanted))
        };
        let view = PanelId::parse(VIEW_PANEL).expect("a built-in panel id is valid");
        if self.dock.panel_rect(&view).is_none() {
            let models: Vec<PathBuf> = paths.iter().filter(|p| has(p, "stl")).cloned().collect();
            if !models.is_empty() {
                self.import(models);
            }
        }
        if let Some(path) = paths.into_iter().find(|path| has(path, "vulcan")) {
            self.apply(open_recent_effect(&path));
        }
    }

    /// Whether a key press goes to something other than a shortcut: a text field, a dialog, the
    /// command palette, or a settings window that waits for a new shortcut.
    fn keys_blocked(&self) -> bool {
        let capturing = self
            .settings
            .as_ref()
            .is_some_and(PrefsWindow::is_capturing);
        self.prompt.is_some()
            || self.palette.is_some()
            || self.closing.is_some()
            || self.recovery.is_some()
            || capturing
    }

    /// Starts the actions of the keys pressed this frame. A plain Space goes to a focused widget
    /// and a plain arrow key to an open menu.
    fn dispatch_shortcuts(&mut self, ctx: &egui::Context) {
        let escape_claimed = take_escape_claim(ctx);
        if self.keys_blocked() || ctx.text_edit_focused() {
            return;
        }
        let platform = self.core.platform;
        let (events, pointer) =
            ctx.input(|input| (input.events.clone(), input.pointer.latest_pos()));
        let mut used = Vec::new();
        for (index, event) in events.iter().enumerate() {
            let Some(chord) = press_of(event, platform) else {
                continue;
            };
            if chord == plain(Key::Escape) && escape_claimed {
                continue;
            }
            if chord == plain(Key::Space) && ctx.memory(|memory| memory.focused().is_some()) {
                continue;
            }
            let arrows = [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
            ];
            if arrows.iter().any(|arrow| chord == plain(*arrow)) && egui::Popup::is_any_open(ctx) {
                continue;
            }
            let panel = self.dock.key_panel(pointer);
            let found = self
                .session()
                .keymap()
                .lookup(&chord, panel.as_ref())
                .cloned();
            match found {
                Some(Action::Command(command)) => self.invoke(&command),
                Some(Action::Choice { command, option }) => {
                    if let Some(effect) = choice_effect(self.session(), &command, &option) {
                        self.apply(effect);
                    }
                }
                _ => continue,
            }
            used.push(index);
        }
        if !used.is_empty() {
            ctx.input_mut(|input| {
                let mut at = 0;
                input.events.retain(|_| {
                    at += 1;
                    !used.contains(&(at - 1))
                });
            });
        }
    }

    /// The menu bar, the status bar and the dock.
    fn draw(&mut self, ui: &mut egui::Ui, effects: &mut Vec<PanelEffect>) {
        let remote = self.remote_status(ui.ctx());
        let env = self.core.env(self.keys_blocked());
        let visible = self.dock.visible_panels();
        let bar = MenuBar {
            env,
            placements: &self.ui_registry,
            recent: env.recent,
            visible: &visible,
            tool: &self.tool,
            workspace: self.dock.workspace(),
        };
        let top = egui::Panel::top("menu_bar");
        let chosen = top.show(ui, |ui| bar.show(ui, effects)).inner;
        effects.extend(chosen.into_iter().map(PanelEffect::Invoke));
        let buttons = self.ui_registry.toolbar_items();
        if !buttons.is_empty() {
            let clicked = egui::Panel::top("tool_bar")
                .show(ui, |ui| {
                    button_row::show(ui, env, buttons, &self.ui_registry)
                })
                .inner;
            effects.extend(clicked.into_iter().map(PanelEffect::Invoke));
        }
        let stop = egui::Panel::bottom("status_bar")
            .show(ui, |ui| {
                status::show(
                    ui,
                    env.strings,
                    env.engine.session(),
                    env.engine.jobs(),
                    self.message.as_deref(),
                    remote.as_deref(),
                )
            })
            .inner;
        effects.extend(stop.map(PanelEffect::CancelJob));
        egui::CentralPanel::default().show(ui, |ui| {
            self.dock.ui(ui, env, &self.ui_registry, effects);
        });
    }

    /// The palette, the settings window and the dialogs.
    fn draw_windows(&mut self, ctx: &egui::Context, effects: &mut Vec<PanelEffect>) {
        if let Some(mut prompt) = self.prompt.take() {
            let session = self.core.engine.session();
            let env = PromptEnv {
                strings: &self.core.strings,
                dialogs: self.dialogs.as_deref(),
                session,
            };
            match prompt.show(ctx, &env) {
                PromptAnswer::Open => self.prompt = Some(prompt),
                PromptAnswer::Cancel => {}
                PromptAnswer::Run(params) => effects.push(PanelEffect::Run {
                    command: prompt.command().clone(),
                    params,
                    gesture: None,
                }),
            }
        }
        if let Some(mut palette) = self.palette.take() {
            let env = self.core.env(true);
            let entries = entries(env, env.recent);
            match palette.show(ctx, &entries, env.strings) {
                PaletteAnswer::Open => self.palette = Some(palette),
                PaletteAnswer::Close => {}
                PaletteAnswer::Choose(entry) => effects.push(match entry.action {
                    PaletteAction::Command(command) => PanelEffect::Invoke(command),
                    PaletteAction::Recent(path) => open_recent_effect(&path),
                }),
            }
        }
        self.draw_settings(ctx);
        if self.closing.is_none()
            && let Some(mut recovery) = self.recovery.take()
        {
            if let Some((command, params)) = recovery.show(ctx, &self.core.strings) {
                effects.push(PanelEffect::Run {
                    command,
                    params,
                    gesture: None,
                });
            }
            self.recovery = Some(recovery).filter(RecoveryDialog::is_waiting);
        }
        self.draw_unsaved(ctx);
    }

    fn draw_settings(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.settings.take() else {
            return;
        };
        let escape_closes = self.prompt.is_none();
        let remote = self.remote.as_ref().map(|remote| RemoteView {
            preferences: &self.core.preferences.remote,
            address: remote.address,
            error: remote.error.as_ref(),
        });
        let env = self.core.env(true);
        let answer = window.show(ctx, env, &self.core.preferences, remote, escape_closes);
        let changed = !answer.changes.is_empty();
        for change in answer.changes {
            self.apply_preference(ctx, change);
        }
        if changed {
            save_settings(
                &self.preferences_file,
                prefs::to_json(&self.core.preferences),
            );
        }
        if !answer.close {
            self.settings = Some(window);
        }
    }

    fn apply_preference(&mut self, ctx: &egui::Context, change: PrefsChange) {
        match change {
            PrefsChange::Theme(theme) => {
                self.core.preferences.theme = theme;
                apply_theme(ctx, theme);
            }
            // The engine takes the limit when it starts.
            PrefsChange::MemoryLimit(limit) => self.core.preferences.memory_limit_bytes = limit,
            PrefsChange::Bind { chord, action } => self.change_keymap(|keymap, _| {
                keymap.bind(chord, action);
            }),
            PrefsChange::Unbind { chord, action } => self.change_keymap(|keymap, _| {
                keymap.unbind(&chord, &action);
            }),
            PrefsChange::ResetKeymap => {
                self.change_keymap(|keymap, defaults| keymap.clone_from(defaults));
            }
            PrefsChange::RemoteOn(true) => self.start_remote(),
            PrefsChange::RemoteOn(false) => self.stop_remote(ctx),
            PrefsChange::CopyKey => {
                if let Some(key) = &self.core.preferences.remote.key {
                    ctx.copy_text(key.clone());
                }
            }
            PrefsChange::RenewKey => self.renew_remote_key(ctx),
        }
    }

    /// Changes the shortcuts with `change`, which also gets the shortcuts the program ships
    /// with, and keeps in the preferences how they differ from those.
    fn change_keymap(&mut self, change: impl FnOnce(&mut Keymap, &Keymap)) {
        let registry = self.core.engine.session().registry();
        let defaults = Keymap::from_registry(registry, self.core.platform).0;
        let keymap = self.core.engine.keymap_mut();
        change(keymap, &defaults);
        self.core.preferences.keymap = KeymapOverrides::diff(&defaults, keymap);
    }

    /// Keeps the window open while the project has changes, and asks about them.
    fn ask_before_closing(&mut self, ctx: &egui::Context) {
        let requested = ctx.input(|input| input.viewport().close_requested());
        let modified = self.session().editor().is_modified();
        if !requested || self.should_close || !modified {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        match &self.closing {
            Some(Closing::Saving(..) | Closing::Picking(..)) => {}
            _ => self.closing = Some(Closing::Asking(Then::Close)),
        }
    }

    fn draw_unsaved(&mut self, ctx: &egui::Context) {
        let then = match self.closing.take() {
            Some(Closing::Asking(then)) => then,
            other => {
                self.closing = other;
                return;
            }
        };
        let strings = &self.core.strings;
        let name = file_title(strings, self.core.engine.session().path());
        let lines = [strings.format(ShellText::UnsavedLead, &[("name", &name)])];
        let buttons =
            [ShellText::Save, ShellText::Discard, ShellText::Cancel].map(|text| strings.text(text));
        let title = strings.text(ShellText::UnsavedTitle);
        match show_dialog(ctx, "unsaved_dialog", title, &lines, &buttons, Some(2)) {
            DialogAnswer::Open => self.closing = Some(Closing::Asking(then)),
            DialogAnswer::Button(0) => self.save_then(then),
            DialogAnswer::Button(1) => self.proceed(ctx, then),
            DialogAnswer::Button(_) => {}
        }
    }

    /// Saves the project, asking where when it has no file, and goes on once it is written.
    fn save_then(&mut self, then: Then) {
        let save = CommandId::parse(CMD_SAVE).expect("a built-in command id is valid");
        match self.core.engine.run(&save, &ParamValues::new(), None) {
            Ok(Ran::Job(job)) => self.closing = Some(Closing::Saving(job, then)),
            Ok(Ran::Done) => {}
            Err(CommandError::NoPath) => {
                let Some(dialogs) = &self.dialogs else {
                    self.message = Some(self.core.strings.message(&CommandError::NoPath.message()));
                    return;
                };
                let extensions = ["vulcan".to_owned()];
                let suggested = crate::invoke::suggested_name(
                    &self.core.strings,
                    self.core.engine.session(),
                    &extensions,
                );
                let title = self.core.strings.text(ShellText::Save);
                let pick = dialogs.pick_save(title, &extensions, &suggested);
                self.closing = Some(Closing::Picking(pick, then));
            }
            Err(error) => self.message = Some(self.core.strings.message(&error.message())),
        }
    }

    /// Takes in the save picker and the save that the question about unsaved changes waits for.
    fn finish_save(&mut self, ctx: &egui::Context) {
        match self.closing.take() {
            Some(Closing::Picking(pick, then)) => match pick.poll() {
                Poll::Pending => {
                    ctx.request_repaint_after(PICK_POLL);
                    self.closing = Some(Closing::Picking(pick, then));
                }
                Poll::Ready(Some(path)) => self.save_as_then(path, then),
                Poll::Ready(None) => {}
            },
            Some(Closing::Saving(job, then)) => {
                let running = self
                    .core
                    .engine
                    .jobs()
                    .iter()
                    .any(|info| info.id == job && info.state == JobState::Running);
                if running {
                    self.closing = Some(Closing::Saving(job, then));
                } else if !self.session().editor().is_modified() {
                    self.proceed(ctx, then);
                }
                // A failed save leaves the window open; the status bar says why.
            }
            other => self.closing = other,
        }
    }

    fn save_as_then(&mut self, path: PathBuf, then: Then) {
        let save = CommandId::parse(CMD_SAVE_AS).expect("a built-in command id is valid");
        let name = ParamName::new("path").expect("a built-in name is valid");
        let mut params = ParamValues::from([(name, Value::Path(path))]);
        if let Some(def) = self.session().registry().command(&save) {
            add_save_extensions(&def.params, &mut params);
        }
        match self.core.engine.run(&save, &params, None) {
            Ok(Ran::Job(job)) => self.closing = Some(Closing::Saving(job, then)),
            Ok(Ran::Done) => {}
            Err(error) => self.message = Some(self.core.strings.message(&error.message())),
        }
    }

    /// Does what waited for the changes to be saved or given up.
    fn proceed(&mut self, ctx: &egui::Context, then: Then) {
        match then {
            Then::Close => {
                self.should_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Then::Run {
                command,
                mut params,
            } => {
                let discard = ParamName::new("discard").expect("a built-in name is valid");
                params.insert(discard, Value::Bool(true));
                self.run(command, params, None);
            }
        }
    }

    /// Says in the status bar why a job failed, once for each.
    fn tell_failed_jobs(&mut self) {
        for job in self.core.engine.jobs().iter() {
            if let JobState::Failed(why) = &job.state
                && self.told.insert(job.id)
            {
                self.message = Some(self.core.strings.message(why));
            }
        }
    }

    /// Puts a project that was just opened or saved first in the recent list.
    fn note_project_file(&mut self) {
        let path = self.core.engine.session().path();
        if path == self.seen_path.as_deref() {
            return;
        }
        self.seen_path = path.map(Path::to_path_buf);
        if let Some(path) = self.seen_path.clone() {
            self.core.recent.add(path);
            self.save_recent();
        }
    }

    fn save_recent(&self) {
        save_settings(&self.recent_file, recent_to_json(&self.core.recent));
    }

    /// Starts the remote server at launch when the user chose to keep it on, and otherwise leaves
    /// remote control off.
    fn start_remote_at_launch(&mut self) {
        let remote = &mut self.core.preferences.remote;
        let keep = remote.on && remote.keep_on;
        remote.on = false;
        if keep {
            self.start_remote();
        }
    }

    /// Turns remote control on: makes the access key when there is none, then starts the server
    /// with it. A failure leaves remote control off and the reason on the settings page.
    fn start_remote(&mut self) {
        let Some(remote) = self.remote.as_mut() else {
            return;
        };
        let choices = &mut self.core.preferences.remote;
        choices.on = false;
        let key = match &choices.key {
            Some(key) => key.clone(),
            None => match remote.server.new_key() {
                Ok(key) => {
                    choices.key = Some(key.clone());
                    key
                }
                Err(error) => {
                    remote.error = Some(error);
                    return;
                }
            },
        };
        match remote.server.start(&key, self.control.clone()) {
            Ok(address) => {
                remote.address = Some(address);
                remote.error = None;
                choices.on = true;
            }
            Err(error) => {
                remote.address = None;
                remote.error = Some(error);
            }
        }
    }

    /// Turns remote control off: stops the server and ends every change and input call that is
    /// queued or running.
    fn stop_remote(&mut self, ctx: &egui::Context) {
        let Some(remote) = self.remote.as_mut() else {
            return;
        };
        remote.server.stop();
        remote.address = None;
        self.core.preferences.remote.on = false;
        self.driver.end_input_calls(ctx, &self.core.strings);
    }

    /// Replaces the access key. While remote control is on, the server restarts with the new key.
    fn renew_remote_key(&mut self, ctx: &egui::Context) {
        let Some(remote) = self.remote.as_mut() else {
            return;
        };
        match remote.server.new_key() {
            Ok(key) => self.core.preferences.remote.key = Some(key),
            Err(error) => {
                remote.error = Some(error);
                return;
            }
        }
        if self.core.preferences.remote.on {
            self.stop_remote(ctx);
            self.start_remote();
        }
    }

    /// The status bar's text for remote control, while the server runs.
    fn remote_status(&self, ctx: &egui::Context) -> Option<String> {
        let remote = self.remote.as_ref()?;
        let address = remote.address?.to_string();
        let args = [("address", address.as_str())];
        let age = remote.server.last_call().map(|at| at.elapsed());
        match age.filter(|age| *age < CALLER_SHOWN) {
            Some(age) => {
                ctx.request_repaint_after(CALLER_SHOWN - age);
                Some(self.core.strings.format(ShellText::RemoteCaller, &args))
            }
            None => Some(self.core.strings.format(ShellText::RemoteOn, &args)),
        }
    }

    /// Stops the server, keeps the layout and closes the engine.
    pub(crate) fn close(mut self) {
        if let Some(remote) = self.remote.as_mut() {
            remote.server.stop();
        }
        match self.dock.save() {
            Ok(true) => {}
            Ok(false) => tracing::warn!("{}", self.dock.unusable_message().unwrap_or_default()),
            Err(error) => tracing::warn!(%error, "the layout could not be saved"),
        }
        if let Err(error) = self.core.engine.close() {
            tracing::error!(%error, "the engine did not close in order");
        }
    }
}

fn save_settings(file: &SettingsFile, body: serde_json::Map<String, serde_json::Value>) {
    if let Err(error) = file.save(body) {
        tracing::warn!(%error, "a settings file could not be saved");
    }
}

/// The default layout of each workspace.
fn default_slots() -> [Slots; 2] {
    let panel = |id: &str| PanelId::parse(id).expect("a built-in panel id is valid");
    let mut bottom = vec![panel("lists.problems"), panel("lists.tasks")];
    if cfg!(feature = "profile") {
        bottom.push(panel("profiler.main"));
    }
    let prepare = Slots {
        left: Vec::new(),
        centre: vec![panel(VIEW_PANEL)],
        bottom: bottom.clone(),
        right: vec![
            vec![panel("lists.objects"), panel("lists.history")],
            vec![panel("lists.steps")],
            vec![panel(shell_mod::PANEL_PROPERTIES)],
        ],
        shares: [0.0, 0.74, 0.26],
    };
    let graph = Slots {
        left: vec![vec![panel(VIEW_PANEL)]],
        centre: vec![panel("graph.view")],
        bottom,
        right: vec![vec![panel(shell_mod::PANEL_PROPERTIES)]],
        shares: [0.3, 0.48, 0.22],
    };
    [prepare, graph]
}

/// The window eframe runs.
struct ShellWindow {
    /// The shell, taken when the window exits.
    app: Option<ShellApp>,
    /// The toolkit's number of the last frame that was started.
    started_frame: Option<u64>,
    pacer: FramePacer,
}

impl ShellWindow {
    /// Starts a frame: waits until the frame rate cap allows it, then marks it for the scope
    /// timers, so a profile counts the wait as time between frames.
    fn start_frame(&mut self, cap: u32) {
        let wait = self.pacer.wait(Instant::now(), frame_interval(cap));
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        vulcan_prof::frame!();
        #[cfg(feature = "profile")]
        crate::toolkit_timers::begin_frame();
    }
}

impl eframe::App for ShellWindow {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(app) = &mut self.app {
            app.keep_control_awake(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let Some(cap) = self
            .app
            .as_ref()
            .map(|app| app.preferences().frame_rate_cap)
        else {
            return;
        };
        // The toolkit runs this once for every pass of a frame it draws; the frame starts at the
        // first.
        let frame = ui.ctx().cumulative_frame_nr();
        if self.started_frame != Some(frame) {
            self.started_frame = Some(frame);
            self.start_frame(cap);
        }
        if let Some(app) = &mut self.app {
            app.frame(ui);
            if app.should_close() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn on_exit(&mut self) {
        if let Some(app) = self.app.take() {
            app.close();
        }
    }
}

/// Opens the window and runs the application in it until the user quits.
pub fn run(config: ShellConfig) -> Result<(), ShellError> {
    let mut app = ShellApp::new(config)?;
    let title = app.strings().text(Text::AppTitle).to_owned();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title.clone())
        .with_inner_size(WINDOW_SIZE);
    match eframe::icon_data::from_png_bytes(ICON_PNG) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(error) => tracing::warn!(%error, "the window icon could not be read"),
    }
    let options = eframe::NativeOptions {
        viewport,
        depth_buffer: 32,
        wgpu_options: gpu::wgpu_options(),
        ..eframe::NativeOptions::default()
    };
    let create: eframe::AppCreator<'_> = Box::new(move |creation| {
        app.core.gpu = gpu::attach(creation.wgpu_render_state.as_ref());
        app.core.render_state = creation.wgpu_render_state.clone();
        Ok(Box::new(ShellWindow {
            app: Some(app),
            started_frame: None,
            pacer: FramePacer::new(),
        }))
    });
    eframe::run_native(&title, options, create)
        .map_err(|error| ShellError::Window(error.to_string()))
}
