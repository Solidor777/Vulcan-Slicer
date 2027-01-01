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
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use eframe::egui_wgpu::RenderState;
use vulcan_cmd::control::server::{RemoteServer, RemoteServerError};
use vulcan_cmd::control::{ControlHandle, PendingCall, ThemesInfo, control_channel};
use vulcan_cmd::engine::{Engine, EngineConfig, EngineError, Ran};
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{
    Action, CommandError, CommandId, JobId, JobState, Key, Keymap, Mod, PanelId, Platform,
};
use vulcan_graph::{
    ChoiceOption, Message, ObjectId, ParamDef, ParamName, ParamType, ParamValues, Value,
    built_in_name,
};
use vulcan_profile::Kind;
use vulcan_task::PoolConfig;

use crate::asks::{self, Asked};
use crate::control::{Driver, Service, wake};
use crate::dirs::AppDirs;
use crate::dock::Workspace;
use crate::dock::{Dock, LAYOUTS_FILE, Slots};
use crate::frame_pacer::{FRAME_INTERVAL, FramePacer};
use crate::gpu::{self, GpuHealth};
use crate::icons::install_fonts;
use crate::import_unit::{UnitAnswer, UnitAsk};
use crate::invoke::{
    FileDialogs, PICK_POLL, ParamPrompt, PendingPick, PickInFlight, PromptAnswer, PromptEnv,
    add_save_extensions, file_kinds, offer_machine_ending, start_pick,
};
use crate::labels;
use crate::menu::{MenuBar, choice_effect, open_recent_effect};
use crate::palette::{Palette, PaletteAction, PaletteAnswer, entries};
use crate::panel_context::{PaneFocus, PanelEffect, PanelEnv};
use crate::pictures::ViewPictures;
use crate::prefs::{self, KeymapOverrides, PREFERENCES_FILE, PREFERENCES_TAG, Preferences};
use crate::prefs_window::{PrefsChange, PrefsWindow, RemoteView};
use crate::preview::{Follow, PreviewUiMod};
use crate::profiles::{BarAsk, OpenProfiles, ProfilesWindow, plate_bar};
use crate::properties::slice_step;
use crate::recovery_ui::{
    DialogAnswer, Offer, RECENT_FILE, RECENT_TAG, RecentFiles, RecoveryDialog, recent_from_json,
    recent_to_json, show_dialog,
};
use crate::settings_file::{SETTINGS_VERSION, SettingsFile, SettingsLoad};
use crate::shape::fills::chosen_fill;
use crate::shell_mod::{self, Bus, CMD_AUTO_SLICE, WindowRequest};
use crate::shell_ui_mod::ShellUiMod;
use crate::shortcuts::{escape_claimed, plain, press_of};
use crate::status::{self, file_title};
use crate::strings::define_texts;
use crate::support::{SupportUiMod, supports_line};
use crate::theme::{CMD_CHOOSE, SharedThemes, ThemeMod, Themes, apply_theme, lock, themes_info};
use crate::view3d::{HoleRef, View3dText, keep_picked_hole};
use crate::{
    GraphUiMod, ListsUiMod, NavAction, NavigationMap, PanelContext, PointerButton, Strings, Text,
    ThemeChoice, UiMod, UiRegistry, UiRegistryError, View3dUiMod,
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
        LostTitle => "shell.lost_edits_title" = "Save print file",
        LostOne => "shell.lost_edit"
            = "1 hand edit lost its place. The print file will not have it.",
        /// Placeholder: `count`.
        LostMany => "shell.lost_edits"
            = "{count} hand edits lost their place. The print file will not have them.",
        SaveAnyway => "shell.save_anyway" = "Save anyway",
        ShowLost => "shell.show_lost_edits" = "Show them",
        RunningTitle => "shell.running_title" = "Still running",
        /// Placeholders: `name`.
        StillRunning => "shell.still_running" = "{name} is still running. Closing stops it.",
        CloseAnyway => "shell.close_anyway" = "Close anyway",
        PickerOpen => "shell.picker_open" = "Close the open file window first.",
        /// Placeholders: `turn`, `move`.
        SelectHint => "shell.select_hint"
            = "Click a model, or drag a box. {turn} button turns, {move} button moves.",
        ButtonLeft => "shell.button_left" = "Left",
        ButtonMiddle => "shell.button_middle" = "Middle",
        ButtonRight => "shell.button_right" = "Right",
        /// Placeholder: `hint`.
        EscapeBack => "shell.escape_back" = "{hint} Escape: back",
        PickOtherHint => "shell.pick_other_hint" = "Click the other model.",
        HandleHint => "shell.handle_hint" = "Drag a handle; Ctrl snaps.",
        FaceHint => "shell.face_hint" = "Click a flat area to put it on the plate.",
        CutPlaneHint => "shell.cut_plane_hint" = "Click a face to set the plane.",
        CutHint => "shell.cut_hint" = "Click a face or drag; Ctrl snaps.",
        AttachHint => "shell.attach_hint" = "Click the model, then its new place.",
        DrainHoleHint => "shell.drain_hole_hint" = "Click to add or choose a hole.",
        MeasureHint => "shell.measure_hint" = "Click two places to measure.",
        PaintHint => "shell.paint_hint" = "Drag to paint; Shift erases.",
        SelectSupportHint => "shell.select_support_hint" = "Click a support; drag its ends",
        AddSupportHint => "shell.add_support_hint" = "Click the model to add a support there.",
        BraceHint => "shell.brace_hint" = "Click two supports to join them with a cross bar",
        ClearTitle => "shell.clear_title" = "Clear history",
        /// Placeholders: `size`.
        ClearAsk => "shell.clear_ask" = "This removes every earlier state for good and frees {size} of disk space. The project stays as it is now.",
        /// Placeholders: `address`.
        RemoteOn => "shell.remote_on" = "Outside control on at {address}",
        PreviewHint => "shell.preview_hint" = "Page Up/Down: layer. X: cross-section.",
        /// Placeholders: `address`.
        RemoteCaller => "shell.remote_caller" = "A program is connected at {address}",
    }
}

/// The inner size a new window opens with, logical pixels.
const WINDOW_SIZE: [f32; 2] = [1280.0, 800.0];

/// The inner size the window cannot be made smaller than, logical pixels.
const SMALLEST_WINDOW_SIZE: [f32; 2] = [900.0, 600.0];

/// The window's icon.
const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon/vulcan-slicer-256.png");

/// How long after a program's last call the status bar says that one is connected.
const CALLER_SHOWN: Duration = Duration::from_secs(30);

const CMD_OPEN: &str = "file.open";
const CMD_RECOVER: &str = "file.recover";
const CMD_SAVE: &str = "file.save";
const CMD_SAVE_AS: &str = "file.save_as";
const CMD_IMPORT: &str = "file.import";
const CMD_REPLACE_FILE: &str = "step.replace_file";
const CMD_EXPORT: &str = "file.export";
const CMD_TOOL: &str = "view.tool";
const CMD_CLEAR_HISTORY: &str = "history.clear";
const CMD_SLICE: &str = "slice.run";
const CMD_SAVE_PRINT: &str = "slice.save";
/// The panel that lists the hand edits.
const EDITS_PANEL: &str = "support.edits";
/// The panel that draws the 3D view.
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
    files: Vec<PathBuf>,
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
            files: Vec::new(),
        }
    }

    /// Sets the files the window starts with: a project is opened and model files are imported, as
    /// if they had been dropped on the window.
    pub fn with_files(mut self, files: Vec<PathBuf>) -> ShellConfig {
        self.files = files;
        self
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
    recent: RecentFiles,
    platform: Platform,
    gpu: GpuHealth,
    render_state: Option<RenderState>,
    /// The graph view's mod, which shares what the view shows.
    graph: GraphUiMod,
}

impl Core {
    fn env(&self, keys_blocked: bool) -> PanelEnv<'_> {
        PanelEnv {
            engine: &self.engine,
            strings: &self.strings,
            navigation: &self.preferences.navigation,
            toggles: &self.toggles,
            graph: &self.graph,
            platform: self.platform,
            gpu: self
                .render_state
                .as_ref()
                .filter(|_| self.gpu.is_available()),
            keys_blocked,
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
    /// The themes, which the theme commands share.
    themes: SharedThemes,
    recent_file: SettingsFile,
    /// The project's file in the last frame, which tells an open or a save.
    seen_path: Option<PathBuf>,
    palette: Option<Palette>,
    settings: Option<PrefsWindow>,
    /// The window over the saved machines and resins.
    profiles: ProfilesWindow,
    prompt: Option<ParamPrompt>,
    picking: Option<Picking>,
    /// The question which unit model files are in, while it is open.
    unit_ask: Option<UnitAsk>,
    /// The imports the person started that the view has yet to frame.
    framing: Vec<JobId>,
    /// The names of what was just copied, which the system's clipboard has yet to get.
    copied: Option<String>,
    /// Whether Quit was chosen and the window has not been asked to close yet.
    quitting: bool,
    recovery: Option<RecoveryDialog>,
    closing: Option<Closing>,
    /// The job that reads the project to put in place of the open one, with the command and
    /// settings that started it.
    opening: Option<(JobId, CommandId, ParamValues)>,
    /// Asks for the picture of the layer the Preview workspace looks at.
    follow: Follow,
    /// The project and its revision whose plate was last seen being sliced, or was sliced by
    /// itself.
    sliced: Option<(u64, u64)>,
    /// The plate that gets the resin of the import the bar or the Profiles window asked for.
    resin_for: Option<ObjectId>,
    /// The status bar's message.
    message: Option<String>,
    /// What the last command of a drag said, shown once the drag is over.
    drag_said: Option<Option<String>>,
    /// The message of the save that failed last.
    failed_save: Option<String>,
    /// The failed jobs already told in the status bar.
    told: BTreeSet<JobId>,
    /// The 3D view's mod, which shares the state of the view drawn.
    view: View3dUiMod,
    /// The picked drain hole, as this frame found it, which Delete takes out.
    picked_hole: Option<HoleRef>,
    /// The fill chosen in the list of a step, by its step and number, which Delete takes out.
    chosen_fill: Option<(ObjectId, u32)>,
    /// The files the window starts with, until the first frame has taken them.
    start_files: Vec<PathBuf>,
    /// The settings of a save of a print file and the number of hand edits it would leave out,
    /// while the question about them is open.
    lost_save: Option<(ParamValues, i64)>,
    /// Whether the last frame ended in the Support workspace.
    in_support: bool,
    /// The bytes the question whether to clear the history names, while it is open.
    clearing: Option<u64>,
    dialogs: Option<Box<dyn FileDialogs>>,
    control: ControlHandle,
    driver: Driver,
    service: Service,
    remote: Option<Remote>,
    /// The pass in which fonts, colours and wakers were set up, once they are.
    set_up_at: Option<u64>,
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
        mods.push(Box::new(PreviewUiMod));
        mods.extend(shell_mod::window_mods(&bus));
        let mut themes = Themes::load(&config.dirs.config, preferences.own_base);
        themes.choose(preferences.theme.clone());
        let themes = Arc::new(Mutex::new(themes));
        mods.push(Box::new(ThemeMod(Arc::clone(&themes))));
        #[cfg(feature = "profile")]
        mods.push(Box::new(crate::ProfilerUiMod));
        mods.extend(config.mods);
        let mut engine = Engine::new(EngineConfig {
            data: config.dirs.data.clone(),
            pool: PoolConfig::default(),
            memory_limit_bytes: preferences.memory_limit_bytes,
            mods,
            steps: Vec::new(),
            pictures: Some(Arc::new(ViewPictures)),
        })?;
        let registry = Arc::clone(engine.session().registry());
        preferences.keymap.apply(engine.keymap_mut(), &registry);
        let strings = Strings::new(Arc::clone(engine.session().registry()));

        let graph = GraphUiMod::default();
        let mut ui_mods: Vec<&dyn UiMod> = vec![
            &ShellUiMod,
            &ListsUiMod,
            &view,
            &graph,
            &PreviewUiMod,
            &SupportUiMod,
        ];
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
        for path in lock(&themes).unusable() {
            let path = path.display().to_string();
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
                graph,
                engine,
                strings,
                preferences,
                toggles: shell_mod::toggles().collect(),
                recent,
                platform: Platform::current(),
                gpu: GpuHealth::unavailable(),
                render_state: None,
            },
            ui_registry,
            dock,
            bus,
            preferences_file,
            themes,
            recent_file,
            seen_path: None,
            palette: None,
            settings: None,
            profiles: ProfilesWindow::default(),
            prompt: None,
            picked_hole: None,
            chosen_fill: None,
            picking: None,
            unit_ask: None,
            framing: Vec::new(),
            copied: None,
            failed_save: None,
            drag_said: None,
            quitting: false,
            recovery,
            closing: None,
            opening: None,
            follow: Follow::default(),
            sliced: None,
            resin_for: None,
            message: (!messages.is_empty()).then(|| messages.join(" ")),
            told: BTreeSet::new(),
            view,
            start_files: config.files,
            clearing: None,
            lost_save: None,
            in_support: false,
            dialogs: config.file_dialogs,
            control,
            driver: Driver::new(queue),
            service: Service::default(),
            remote,
            set_up_at: None,
            should_close: false,
        };
        app.start_remote_at_launch();
        Ok(app)
    }

    /// Does the work of a frame that needs no drawing: jobs, control calls, saving, opening and
    /// closing. The toolkit calls it before every frame it draws, and on its own while the window
    /// is minimized or covered.
    pub fn logic(&mut self, ctx: &egui::Context) {
        // Fonts set in a frame are usable from the next one.
        if self.set_up_at.is_none() {
            self.set_up_at = Some(ctx.cumulative_pass_nr());
            install_fonts(ctx);
            let mut themes = lock(&self.themes);
            // The look set up here is the one chosen at the start.
            themes.take_change();
            apply_theme(ctx, &self.core.preferences.theme, &themes);
            drop(themes);
            let waker = ctx.clone();
            self.core.engine.set_waker(move || waker.request_repaint());
            self.driver.attach(ctx);
            ctx.request_repaint();
            return;
        }
        self.core.engine.pump();
        self.serve_control(ctx);
        self.finish_pick(ctx);
        self.finish_save(ctx);
        self.finish_open();
        self.ask_before_closing(ctx);
        let files = std::mem::take(&mut self.start_files);
        self.take_files(files);
        if std::mem::take(&mut self.quitting) {
            // Closing this way asks what the window's close button asks.
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.slice_by_itself(ctx);
        self.tell_ended_jobs();
        self.frame_imports(ctx);
        self.note_project_file();
        self.keep_control_awake(ctx);
    }

    /// Draws one frame of the window into `ui` and carries out what was asked for there. It
    /// follows `logic` in the same frame.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self
            .set_up_at
            .is_none_or(|at| ctx.cumulative_pass_nr() <= at)
        {
            ctx.request_repaint();
            return;
        }
        self.take_dropped_files(&ctx);
        self.dispatch_shortcuts(&ctx);

        let mut effects = Vec::new();
        self.draw(ui, &mut effects);
        self.draw_windows(&ctx, &mut effects);
        for effect in effects {
            self.apply(effect);
        }
        // The toolkit sends a paste only while the system's clipboard holds text.
        if let Some(text) = self.copied.take() {
            ctx.copy_text(text);
        }
        self.take_requests(&ctx);
        self.keep_re_place(&ctx);
        self.view.keep_tool(self.dock.workspace());
        let preview = self.dock.workspace() == Workspace::Preview;
        self.view.set_in_preview(preview);
        self.view
            .set_in_support(self.dock.workspace() == Workspace::Support);
        if preview && self.follow.look(&mut self.core.engine) {
            ctx.request_repaint();
        }
        self.hold_results_while_dragging(&ctx);
        if self.quitting {
            ctx.request_repaint();
        }
    }

    /// Keeps the results of jobs waiting while the pointer is down in a drag, so that none comes
    /// between its edits. What the last edit of a drag said is shown once the drag is over. The
    /// drag is read from the toolkit each frame, so every way it can end releases the results.
    fn hold_results_while_dragging(&mut self, ctx: &egui::Context) {
        let held =
            ctx.input(|input| input.pointer.any_down() && input.pointer.latest_pos().is_some());
        let dragging = held && ctx.dragged_id().is_some();
        self.core.engine.hold_results(dragging);
        if !dragging && let Some(said) = self.drag_said.take() {
            self.message = said;
            ctx.request_repaint();
        }
    }

    /// Takes a request to put a hand edit anew to the Support workspace, where the click that
    /// answers it counts. The request ends when its edit or project is gone, and when the person
    /// leaves that workspace.
    fn keep_re_place(&mut self, ctx: &egui::Context) {
        let in_support = self.dock.workspace() == Workspace::Support;
        let left = std::mem::replace(&mut self.in_support, in_support) && !in_support;
        let Some(wanted) = crate::support::asked_re_place(ctx) else {
            return;
        };
        if left || !wanted.stands(self.core.engine.session()) {
            crate::support::ask_re_place(ctx, None);
        } else if !in_support {
            self.dock.show_workspace(Workspace::Support);
            // The list says where to click, so it is in sight too.
            self.dock
                .show_panel(&PanelId::parse(EDITS_PANEL).expect("a built-in panel id is valid"));
            self.in_support = true;
        } else {
            return;
        }
        // What the request says and where it shows are drawn again.
        ctx.request_repaint();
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

    /// Keeps frames coming while a control call waits or something is held down. A call that
    /// needs the window drawn brings a minimized window back, and a hidden window is drawn only
    /// when asked each time.
    fn keep_control_awake(&mut self, ctx: &egui::Context) {
        if self.driver.needs_drawing() || self.service.needs_drawing() {
            restore(ctx);
            wake(ctx);
        } else if self.driver.holds() {
            wake(ctx);
        } else if self.driver.busy() || self.service.busy() {
            ctx.request_repaint();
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

    /// The 3D view's mod.
    pub(crate) fn view(&self) -> &View3dUiMod {
        &self.view
    }

    /// The id of the tool that is on.
    pub(crate) fn tool(&self) -> &str {
        self.view.tool()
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
        Ok(())
    }

    /// Takes the control calls that arrived: simulated input goes to the driver, the engine
    /// answers what needs no window, and the window answers the rest.
    fn serve_control(&mut self, ctx: &egui::Context) {
        self.driver
            .serve(ctx, &self.core.strings, self.service.busy());
        let mut rest = Vec::new();
        for (request, on_reply) in self.driver.take_app_calls() {
            if let Some(call) = self.core.engine.answer(PendingCall { request, on_reply }) {
                rest.push((call.request, call.on_reply));
            }
        }
        self.take_requests(ctx);
        let mut service = std::mem::take(&mut self.service);
        service.serve(ctx, self, rest);
        self.service = service;
    }

    /// Carries out what the window's own commands asked for.
    fn take_requests(&mut self, ctx: &egui::Context) {
        self.follow_themes(ctx);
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
                WindowRequest::Profiles => self.profiles.reveal(),
                WindowRequest::Quit => self.quitting = true,
                WindowRequest::AutoSlice(on) => {
                    self.core.preferences.auto_slice = on;
                    let body = prefs::to_json(&self.core.preferences);
                    save_settings(&self.preferences_file, body);
                }
            }
        }
    }

    /// Slices the first plate while Preview shows it, the preference is on, every step is worked
    /// out and no pointer is down: once for each revision of the project, so that a run a person
    /// stopped, or one that failed, waits for a change. The run leaves the window as it is and
    /// only its progress is said.
    fn slice_by_itself(&mut self, ctx: &egui::Context) {
        let engine = &self.core.engine;
        if !engine.is_settled() {
            return;
        }
        let document = engine.session().editor().document();
        let Some((plate, _)) = slice_step(document) else {
            return;
        };
        let revision = (engine.session().project(), document.revision());
        let info = engine.slice(plate);
        if info.state == SliceState::Running {
            self.sliced = Some(revision);
            return;
        }
        if self.dock.workspace() != Workspace::Preview
            || !self.core.preferences.auto_slice
            || self.sliced == Some(revision)
            || info.state == SliceState::Ready
            || info.cannot_slice.is_some()
            || ctx.input(|input| input.pointer.any_down())
        {
            return;
        }
        self.sliced = Some(revision);
        let command = shell_mod::command_id(CMD_SLICE);
        let params = ParamValues::from([(built_in_name("plate"), Value::Ref(Some(plate)))]);
        match self.core.engine.run(&command, &params, None) {
            // A job that counts as told says nothing in the status bar when it ends.
            Ok(Ran::Job(job)) => {
                self.told.insert(job);
            }
            Ok(Ran::Done) => {}
            Err(error) => tracing::warn!(?error, "the plate could not be sliced by itself"),
        }
        ctx.request_repaint();
    }

    /// Puts a change of the themes into effect, and keeps the choice in the preferences.
    fn follow_themes(&mut self, ctx: &egui::Context) {
        let mut themes = lock(&self.themes);
        if !themes.take_change() {
            return;
        }
        let chosen = themes.chosen().clone();
        let base = themes.fallback();
        apply_theme(ctx, &chosen, &themes);
        drop(themes);
        let preferences = &mut self.core.preferences;
        if preferences.theme != chosen || preferences.own_base != base {
            preferences.theme = chosen;
            preferences.own_base = base;
            save_settings(&self.preferences_file, prefs::to_json(preferences));
        }
        ctx.request_repaint();
    }

    /// The themes with their colours, for `read_themes`.
    pub(crate) fn read_themes(&self) -> ThemesInfo {
        themes_info(&lock(&self.themes))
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
            PanelEffect::Invoke(command, given) => self.invoke_with(&command, given),
            PanelEffect::CancelGesture(gesture) => {
                self.drag_said = None;
                self.core.engine.cancel_gesture(gesture);
            }
            PanelEffect::CancelJob(id) => {
                self.core.engine.cancel_job(id);
            }
            PanelEffect::AskGhost(model, ask) => self.core.engine.ask_ghost(model, ask),
            PanelEffect::AskHole(model, ask) => self.core.engine.ask_hole(model, ask),
            PanelEffect::AskSkin(model) => {
                self.core.engine.skinned(model);
            }
            PanelEffect::LookNear(plate, offsets) => self.core.engine.look_near(plate, &offsets),
            PanelEffect::WantBody(plate, wanted) => self.core.engine.want_body(plate, wanted),
            PanelEffect::Reveal(workspace, panel) => {
                self.dock.show_workspace(workspace);
                self.dock.reveal(&panel);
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
        let in_gesture = gesture.is_some();
        match self.core.engine.run(&command, &params, gesture) {
            // What a finished command said takes the message place.
            Ok(Ran::Done) => {
                let strings = &self.core.strings;
                let said = self.core.engine.session().said().iter();
                let said: Vec<String> = said.map(|said| strings.message(said)).collect();
                let said = (!said.is_empty()).then(|| said.join(" "));
                if in_gesture {
                    self.drag_said = Some(said);
                } else {
                    self.message = said;
                }
                if ["clipboard.copy", "clipboard.cut"].contains(&command.to_string().as_str()) {
                    self.copied = self.core.engine.session().clip_text();
                }
            }
            Ok(Ran::Job(job)) => {
                self.message = None;
                if command.to_string() == CMD_IMPORT {
                    self.framing.push(job);
                }
                if command.to_string() == CMD_SLICE {
                    self.dock.show_workspace(Workspace::Preview);
                }
                if [CMD_OPEN, CMD_RECOVER].contains(&command.to_string().as_str()) {
                    self.opening = Some((job, command, params));
                }
            }
            Err(CommandError::Failed(why))
                if command.to_string() == CMD_SAVE_PRINT && lost_edits(&why).is_some() =>
            {
                self.lost_save = lost_edits(&why).map(|count| (params, count));
            }
            Err(CommandError::UnsavedChanges) => {
                self.closing = Some(Closing::Asking(Then::Run { command, params }));
            }
            Err(CommandError::NoPath) if command.to_string() == CMD_SAVE => {
                let save_as =
                    CommandId::parse(CMD_SAVE_AS).expect("a built-in command id is valid");
                self.invoke(&save_as);
            }
            Err(error) => {
                self.drag_said = None;
                self.message = Some(self.core.strings.message(&error.message()));
            }
        }
    }

    /// Runs `command` as its menu entry does: what it lacks is asked for first.
    fn invoke(&mut self, command: &CommandId) {
        self.invoke_with(command, ParamValues::new());
    }

    /// Runs `command` with the settings `given`, after asking for those it still lacks.
    fn invoke_with(&mut self, command: &CommandId, given: ParamValues) {
        let session = self.core.engine.session();
        let Some(mut def) = session.registry().command(command).cloned() else {
            return;
        };
        offer_machine_ending(&mut def, session.editor().document());
        if let Some(reason) = self.core.env(false).disabled_reason(command) {
            self.message = Some(self.core.strings.message(&reason));
            return;
        }
        // While a file picker is open, nothing that would open a second one starts.
        let lacks = |param: &&ParamDef| param.default.is_none() && !given.contains_key(&param.name);
        let picks = def.params.defs().iter().filter(lacks).any(|param| {
            let ty = match &param.ty {
                ParamType::List { item, .. } => item,
                ty => ty,
            };
            matches!(ty, ParamType::FilePath { .. })
        });
        if picks && self.picking() {
            return;
        }
        let title = def.label.clone();
        // Only an import that the bar or the Profiles window asks for gives its resin to the plate.
        let resin_for = picks.then(|| self.resin_for.take()).flatten();
        if command.to_string() == CMD_CLEAR_HISTORY {
            self.clearing = Some(self.core.engine.clearable_bytes());
            return;
        }
        // Delete takes the chosen fill, not the step that holds it.
        if command.to_string() == "object.delete"
            && given.is_empty()
            && let Some((step, item)) = self.chosen_fill
        {
            let settings = ParamValues::from([
                (built_in_name("step"), Value::Ref(Some(step))),
                (built_in_name("setting"), Value::Text("fills".to_owned())),
                (built_in_name("item"), Value::Int(item.into())),
            ]);
            self.run(shell_mod::command_id("step.remove_item"), settings, None);
            return;
        }
        let asked = given.is_empty().then(|| {
            let strings = &self.core.strings;
            asks::ask(
                &def,
                session,
                strings,
                &self.core.graph,
                &self.view,
                self.picked_hole,
            )
        });
        match asked.flatten() {
            Some(Asked::Run(params)) => {
                self.run(command.clone(), params, None);
                return;
            }
            Some(Asked::Instead(other, params)) => {
                self.run(other, params, None);
                return;
            }
            Some(Asked::Prompt(prompt)) => {
                self.prompt = Some(*prompt);
                return;
            }
            None => {}
        }
        if command.to_string() == CMD_IMPORT
            && let Some(dialogs) = &self.dialogs
        {
            let kinds = file_kinds(&self.core.strings, &self.model_extensions());
            let pick = dialogs.pick_open_many(&title, &kinds);
            self.picking = Some(Picking::Many(pick));
            return;
        }
        let mut missing = def.params.defs().iter().filter(lacks);
        let (first, more) = (missing.next(), missing.next());
        let Some(first) = first else {
            self.run(command.clone(), given, None);
            return;
        };
        // An exported profile is offered under its own name rather than the project's.
        let named = match given.get(&built_in_name("name")) {
            Some(Value::Text(name)) if command.to_string() == "profile.export" => {
                Some(name.clone())
            }
            _ => None,
        };
        if more.is_none()
            && let Some(dialogs) = &self.dialogs
            && let Some(pick) = start_pick(
                dialogs.as_ref(),
                &title,
                &first.ty,
                &self.core.strings,
                session,
                named.as_deref(),
            )
        {
            let flight = PickInFlight {
                pick,
                command: command.clone(),
                param: first.name.clone(),
                given,
            };
            self.resin_for = resin_for;
            self.picking = Some(Picking::One(flight));
            return;
        }
        self.prompt = Some(if given.is_empty() {
            ParamPrompt::new(&def, title)
        } else {
            let fields = def.params.defs().iter().filter(lacks);
            let fields = fields.map(|def| (def.clone(), Vec::new())).collect();
            ParamPrompt::asking(command.clone(), title, fields, given)
        });
    }

    /// Whether a file picker is open.
    fn picking(&self) -> bool {
        self.picking.is_some() || matches!(self.closing, Some(Closing::Picking(..)))
    }

    /// Runs the command of a file picker that has answered.
    fn finish_pick(&mut self, ctx: &egui::Context) {
        match self.picking.take() {
            None => {}
            Some(Picking::One(one)) => self.finish_one(ctx, one),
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

    /// Runs the command of a picker for one file once it has answered. The plate in `resin_for`
    /// gets the resin the command brings.
    fn finish_one(&mut self, ctx: &egui::Context, one: PickInFlight) {
        match one.pick.poll() {
            Poll::Pending => {
                ctx.request_repaint_after(PICK_POLL);
                self.picking = Some(Picking::One(one));
            }
            Poll::Ready(Some(path)) => {
                let mut params = one.given;
                params.insert(one.param, Value::Path(path));
                let session = self.core.engine.session();
                if let Some(mut def) = session.registry().command(&one.command).cloned() {
                    offer_machine_ending(&mut def, session.editor().document());
                    add_save_extensions(&def.params, &mut params);
                }
                if one.command.to_string() == CMD_REPLACE_FILE {
                    let paths = params.values().filter_map(|value| match value {
                        Value::Path(path) => Some(path.clone()),
                        _ => None,
                    });
                    let paths = paths.collect();
                    self.run_with_unit(one.command, params, paths);
                    return;
                }
                let before = self.resin_names();
                self.run(one.command, params, None);
                let mut after = self.resin_names().into_iter();
                if let Some(plate) = self.resin_for.take()
                    && let Some(new) = after.find(|name| !before.contains(name))
                {
                    let settings = ParamValues::from([
                        (built_in_name("plate"), Value::Ref(Some(plate))),
                        (built_in_name("name"), Value::Text(new.clone())),
                    ]);
                    self.run(shell_mod::command_id("plate.set_resin"), settings, None);
                    if self.profiles.is_open() {
                        self.profiles.open(OpenProfiles::Show(Kind::Resin, new));
                    }
                }
            }
            Poll::Ready(None) => self.resin_for = None,
        }
    }

    /// The names of the saved resins.
    fn resin_names(&self) -> Vec<String> {
        let library = self.core.engine.library();
        let resins = library.all(Kind::Resin).iter();
        resins.map(|resin| resin.name.clone()).collect()
    }

    fn import(&mut self, paths: Vec<PathBuf>) {
        let command = CommandId::parse(CMD_IMPORT).expect("a built-in command id is valid");
        // Files that arrive while the question is open join those it is about.
        let asked = self.unit_ask.take_if(|ask| ask.command == command);
        let unit = asked.as_ref().map(|ask| ask.unit);
        let mut all = asked.map_or_else(Vec::new, |ask| ask.paths);
        all.extend(paths);
        let name = ParamName::new("paths").expect("a built-in name is valid");
        let listed = Value::List(all.iter().cloned().map(Value::Path).collect());
        self.run_with_unit(command, ParamValues::from([(name, listed)]), all);
        if let (Some(unit), Some(ask)) = (unit, &mut self.unit_ask) {
            ask.unit = unit;
        }
    }

    /// Runs `command`, which reads the model files `paths`, after asking for their unit when one
    /// of them states none.
    fn run_with_unit(&mut self, command: CommandId, params: ParamValues, paths: Vec<PathBuf>) {
        match UnitAsk::new(command, params, paths) {
            Ok(ask) => self.unit_ask = Some(ask),
            Err((command, params)) => self.run(command, params, None),
        }
    }

    /// Has the view frame what an import brought in, once its shapes are worked out.
    fn frame_imports(&mut self, ctx: &egui::Context) {
        if self.framing.is_empty() {
            return;
        }
        let settled = self.core.engine.is_settled();
        let jobs = self.core.engine.jobs();
        let mut came_in = false;
        self.framing.retain(|&id| {
            let job = jobs.iter().find(|job| job.id == id);
            match job.map(|job| &job.state) {
                Some(JobState::Running) => true,
                Some(JobState::Done) => {
                    came_in |= settled;
                    !settled
                }
                _ => false,
            }
        });
        if came_in {
            // Run past `run`, so that what the import said stays in the status bar.
            let frame = shell_mod::command_id("view.frame");
            match self.core.engine.run(&frame, &ParamValues::new(), None) {
                Ok(_) => ctx.request_repaint(),
                Err(error) => tracing::warn!(%error, "the view could not frame the import"),
            }
        }
    }

    /// The file endings that the import command reads, as its setting lists them.
    fn model_extensions(&self) -> Vec<String> {
        let command = CommandId::parse(CMD_IMPORT).expect("a built-in command id is valid");
        let registry = self.core.engine.session().registry();
        let def = registry.command(&command);
        match def
            .and_then(|def| def.params.defs().first())
            .map(|def| &def.ty)
        {
            Some(ParamType::List { item, .. }) => match item.as_ref() {
                ParamType::FilePath { extensions, .. } => extensions.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn take_dropped_files(&mut self, ctx: &egui::Context) {
        let paths: Vec<PathBuf> = ctx.input(|input| {
            let files = input.raw.dropped_files.iter();
            files.map(|file| file.path().to_path_buf()).collect()
        });
        self.take_files(paths);
    }

    /// Opens the project among `paths` and imports the model files among them.
    fn take_files(&mut self, paths: Vec<PathBuf>) {
        let has = |path: &Path, wanted: &str| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(wanted))
        };
        let extensions = self.model_extensions();
        let models: Vec<PathBuf> = paths
            .iter()
            .filter(|path| extensions.iter().any(|extension| has(path, extension)))
            .cloned()
            .collect();
        if !models.is_empty() {
            self.import(models);
        }
        if let Some(path) = paths.into_iter().find(|path| has(path, "vulcan")) {
            self.apply(open_recent_effect(&path));
        }
    }

    /// Whether the recovery dialog is up. It waits while a question about unsaved changes is
    /// open and while a recovery runs.
    fn offers_recovery(&self) -> bool {
        let recovering = self
            .opening
            .as_ref()
            .is_some_and(|(_, command, _)| command.to_string() == CMD_RECOVER);
        self.recovery.is_some() && self.closing.is_none() && !recovering
    }

    /// Whether a key press goes to something other than a shortcut: a text field, a dialog, the
    /// command palette, the Profiles window, or the settings window.
    fn keys_blocked(&self) -> bool {
        self.profiles.is_open() || self.keys_blocked_above_profiles()
    }

    /// Whether something that lies over the Profiles window takes the keys.
    fn keys_blocked_above_profiles(&self) -> bool {
        self.prompt.is_some()
            || self.unit_ask.is_some()
            || self.palette.is_some()
            || self.closing.is_some()
            || self.offers_recovery()
            || self.clearing.is_some()
            || self.lost_save.is_some()
            || self.settings.is_some()
    }

    /// Starts the actions of the keys pressed this frame. A plain Space goes to a focused widget
    /// and a plain arrow key to an open menu.
    fn dispatch_shortcuts(&mut self, ctx: &egui::Context) {
        let escape_taken = escape_claimed(ctx);
        self.picked_hole = keep_picked_hole(ctx, self.core.engine.session());
        self.chosen_fill = chosen_fill(ctx, self.core.engine.session());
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
            if chord == plain(Key::Escape) && escape_taken {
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
            // The graph keeps its keys in every workspace: none of a workspace's own takes one.
            let in_graph = panel
                .as_ref()
                .is_some_and(|panel| panel.namespace().as_str() == "graph");
            let workspace = (!in_graph).then(|| self.dock.workspace().key());
            let found = self
                .session()
                .keymap()
                .lookup(&chord, panel.as_ref(), workspace)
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
            view: &self.view,
            workspace: self.dock.workspace(),
        };
        let top = egui::Panel::top("menu_bar");
        let chosen = top.show(ui, |ui| bar.show(ui, effects)).inner;
        let session = env.engine.session();
        let chosen = chosen.into_iter();
        effects.extend(chosen.map(|command| asks::menu_effect(session, command)));
        let invoke = |command| PanelEffect::Invoke(command, ParamValues::new());
        let view = shell_mod::panel_id(VIEW_PANEL);
        let mut cx = PanelContext::new(env, &view, PaneFocus::default(), effects);
        let top = egui::Panel::top("plate_bar");
        match top.show(ui, |ui| plate_bar(ui, &mut cx)).inner {
            Some(BarAsk::Profiles(at)) => self.profiles.open(at),
            Some(BarAsk::ImportResin(plate)) => self.resin_for = Some(plate),
            Some(BarAsk::Say(words)) => self.message = Some(words),
            None => {}
        }
        // The 3D view has the model's tools in Prepare and those of supports in Support.
        // While an item waits for its new place, what a click does is said beside the item.
        let re_placing = crate::support::asked_re_place(ui.ctx()).is_some();
        let told = self.view.told();
        let hint = match self.dock.workspace() {
            _ if self.view.picking() => Some(ShellText::PickOtherHint),
            Workspace::Support if self.view.paints_supports(env.session()) => {
                Some(ShellText::PaintHint)
            }
            Workspace::Support if re_placing => None,
            Workspace::Support if self.view.tool() == "measure" => Some(ShellText::MeasureHint),
            Workspace::Prepare => Some(match self.view.tool() {
                "select" => ShellText::SelectHint,
                "lay_on_face" => ShellText::FaceHint,
                "cut" if !told.plane => ShellText::CutPlaneHint,
                "cut" => ShellText::CutHint,
                "attach" => ShellText::AttachHint,
                "drain_hole" => ShellText::DrainHoleHint,
                "paint" => ShellText::PaintHint,
                "measure" => ShellText::MeasureHint,
                _ => ShellText::HandleHint,
            }),
            Workspace::Support => Some(match self.view.support_tool() {
                "add" => ShellText::AddSupportHint,
                "brace" => ShellText::BraceHint,
                _ => ShellText::SelectSupportHint,
            }),
            Workspace::Preview => Some(ShellText::PreviewHint),
        };
        // With the Add tool drawing fins, the status bar says what the bar of the tool says.
        let unchosen =
            told.unchosen && self.dock.workspace() == Workspace::Prepare && !self.view.picking();
        let hint = match self.view.fin_hint(ui.ctx()) {
            Some(fin) if hint == Some(ShellText::AddSupportHint) => {
                Some(env.strings.text(fin).to_owned())
            }
            _ if unchosen => Some(env.strings.text(View3dText::ChooseModel).to_owned()),
            _ => hint.map(|text| match text {
                ShellText::SelectHint => select_hint(env.strings, env.navigation),
                _ => env.strings.text(text).to_owned(),
            }),
        };
        let hint = hint.map(|hint| match told.back {
            true => env
                .strings
                .format(ShellText::EscapeBack, &[("hint", &hint)]),
            false => hint,
        });
        let supports = (self.dock.workspace() == Workspace::Support)
            .then(|| supports_line(env))
            .flatten();
        let told = status::Told {
            supports: supports.as_deref(),
            message: self.message.as_deref(),
            offer_save_as: self.message.is_some() && self.message == self.failed_save,
            hint: hint.as_deref(),
        };
        let clicked = egui::Panel::bottom("status_bar")
            .show(ui, |ui| {
                status::show(
                    ui,
                    env.strings,
                    env.engine.session(),
                    env.engine.jobs(),
                    told,
                    remote.as_deref(),
                )
            })
            .inner;
        effects.extend(clicked.map(|clicked| match clicked {
            status::Clicked::Stop(job) => PanelEffect::CancelJob(job),
            status::Clicked::SaveAs => invoke(shell_mod::command_id(CMD_SAVE_AS)),
        }));
        egui::CentralPanel::default().show(ui, |ui| {
            self.dock.ui(ui, env, &self.ui_registry, effects);
        });
        self.core.graph.drop_hidden_marks();
    }

    /// The palette, the settings window and the dialogs.
    fn draw_windows(&mut self, ctx: &egui::Context, effects: &mut Vec<PanelEffect>) {
        let escape_closes = !self.keys_blocked_above_profiles();
        let env = self.core.env(true);
        let view = shell_mod::panel_id(VIEW_PANEL);
        let mut cx = PanelContext::new(env, &view, PaneFocus::default(), effects);
        if let Some(plate) = self.profiles.show(ctx, &mut cx, escape_closes) {
            self.resin_for = Some(plate);
        }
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
                    PaletteAction::Command(command) => {
                        PanelEffect::Invoke(command, ParamValues::new())
                    }
                    PaletteAction::With(command, params) => PanelEffect::Invoke(command, params),
                    PaletteAction::Recent(path) => open_recent_effect(&path),
                }),
            }
        }
        if let Some(mut ask) = self.unit_ask.take() {
            match ask.show(ctx, &self.core.strings) {
                UnitAnswer::Open => self.unit_ask = Some(ask),
                UnitAnswer::Cancel => {}
                UnitAnswer::Run(command, params) => effects.push(PanelEffect::Run {
                    command,
                    params,
                    gesture: None,
                }),
            }
        }
        self.draw_settings(ctx);
        if self.offers_recovery()
            && let Some(mut recovery) = self.recovery.take()
        {
            // A program may have recovered or discarded a run from outside.
            recovery.retain(|run| self.core.engine.offers_recovery(run));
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
        self.draw_clear_history(ctx);
        self.draw_lost_save(ctx);
    }

    /// The question before a print file leaves out hand edits, while it is asked.
    fn draw_lost_save(&mut self, ctx: &egui::Context) {
        let Some((params, count)) = &self.lost_save else {
            return;
        };
        let strings = &self.core.strings;
        let line = if *count == 1 {
            strings.text(ShellText::LostOne).to_owned()
        } else {
            strings.format(ShellText::LostMany, &[("count", &count.to_string())])
        };
        let buttons = [
            ShellText::SaveAnyway,
            ShellText::ShowLost,
            ShellText::Cancel,
        ]
        .map(|text| strings.text(text));
        let title = strings.text(ShellText::LostTitle);
        // Saving leaves the lost edits out of the print, so Enter answers as Cancel does unless
        // a button has the keyboard.
        let enter = ctx.memory(|memory| memory.focused().is_none())
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let answer = show_dialog(ctx, "lost_edits_dialog", title, &[line], &buttons, Some(2));
        let answer = if enter {
            DialogAnswer::Button(2)
        } else {
            answer
        };
        match answer {
            DialogAnswer::Open => {}
            DialogAnswer::Button(0) => {
                let mut params = params.clone();
                params.insert(built_in_name("lost_edits"), Value::Int(*count));
                self.lost_save = None;
                self.run(shell_mod::command_id(CMD_SAVE_PRINT), params, None);
            }
            DialogAnswer::Button(1) => {
                self.lost_save = None;
                self.show_lost_edits();
            }
            DialogAnswer::Button(_) => self.lost_save = None,
        }
    }

    /// Goes to the Hand edits of the Support workspace, with the first step selected that has a
    /// lost hand edit.
    fn show_lost_edits(&mut self) {
        self.dock.show_workspace(Workspace::Support);
        self.dock
            .show_panel(&PanelId::parse(EDITS_PANEL).expect("a built-in panel id is valid"));
        if let Some(lost) = self.core.engine.lost_edits().first() {
            let settings = ParamValues::from([
                (built_in_name("objects"), Value::RefList(vec![lost.model])),
                (built_in_name("step"), Value::Ref(Some(lost.step))),
            ]);
            self.run(shell_mod::command_id("select.set"), settings, None);
        }
    }

    /// The question before the history is cleared, while it is asked.
    fn draw_clear_history(&mut self, ctx: &egui::Context) {
        let Some(bytes) = self.clearing else {
            return;
        };
        let strings = &self.core.strings;
        let lines = [strings.format(ShellText::ClearAsk, &[("size", &size_text(bytes))])];
        let buttons = [ShellText::Cancel, ShellText::ClearTitle].map(|text| strings.text(text));
        let title = strings.text(ShellText::ClearTitle);
        match show_dialog(
            ctx,
            "clear_history_dialog",
            title,
            &lines,
            &buttons,
            Some(0),
        ) {
            DialogAnswer::Open => return,
            DialogAnswer::Button(1) => {
                let clear =
                    CommandId::parse(CMD_CLEAR_HISTORY).expect("a built-in command id is valid");
                self.run(clear, ParamValues::new(), None);
            }
            DialogAnswer::Button(_) => {}
        }
        self.clearing = None;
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
        let themes = lock(&self.themes);
        let answer = window.show(
            ctx,
            env,
            &self.core.preferences,
            &themes,
            remote,
            escape_closes,
        );
        drop(themes);
        let before = self.core.preferences.clone();
        for change in answer.changes {
            self.apply_preference(ctx, change);
        }
        if self.core.preferences != before {
            save_settings(
                &self.preferences_file,
                prefs::to_json(&self.core.preferences),
            );
        }
        self.follow_themes(ctx);
        if !answer.close {
            self.settings = Some(window);
        }
    }

    fn apply_preference(&mut self, ctx: &egui::Context, change: PrefsChange) {
        match change {
            PrefsChange::Theme(theme) => {
                let name = match theme {
                    ThemeChoice::System => "System".to_owned(),
                    ThemeChoice::Light => "Light".to_owned(),
                    ThemeChoice::Dark => "Dark".to_owned(),
                    ThemeChoice::Own(name) => name,
                };
                let settings = ParamValues::from([(built_in_name("name"), Value::Text(name))]);
                self.run(shell_mod::command_id(CMD_CHOOSE), settings, None);
            }
            PrefsChange::Run { command, params } => {
                self.run(shell_mod::command_id(command), params, None);
            }
            PrefsChange::Ask { command, params } => {
                self.invoke_with(&shell_mod::command_id(command), params);
            }
            PrefsChange::Preview(theme) => lock(&self.themes).preview(&theme),
            PrefsChange::AutoSlice(on) => {
                let settings = ParamValues::from([(built_in_name("on"), Value::Bool(on))]);
                self.run(shell_mod::command_id(CMD_AUTO_SLICE), settings, None);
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
        if !requested || self.should_close {
            return;
        }
        if self.profiles.holds_close() {
            hold_open(ctx);
            return;
        }
        if !self.session().editor().is_modified() && self.writing().is_empty() {
            return;
        }
        hold_open(ctx);
        match &self.closing {
            Some(Closing::Saving(..) | Closing::Picking(..)) => {}
            _ => self.closing = Some(Closing::Asking(Then::Close)),
        }
    }

    /// The names of the exports, imports and print file writes that still run, which closing would stop.
    fn writing(&self) -> Vec<String> {
        let registry = self.core.engine.session().registry();
        self.core
            .engine
            .jobs()
            .iter()
            .filter(|job| {
                job.state == JobState::Running
                    && [CMD_EXPORT, CMD_IMPORT, CMD_SAVE_PRINT]
                        .contains(&job.command.to_string().as_str())
            })
            .map(|job| {
                let strings = &self.core.strings;
                labels::command_name(strings, registry, &self.core.toggles, &job.command)
            })
            .collect()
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
        let modified = self.session().editor().is_modified();
        let running = match then {
            Then::Close => self.writing(),
            Then::Run { .. } => Vec::new(),
        };
        let mut lines: Vec<String> = running
            .iter()
            .map(|name| strings.format(ShellText::StillRunning, &[("name", name)]))
            .collect();
        let (title, buttons): (_, &[ShellText]) = if modified {
            let name = file_title(strings, self.core.engine.session().path());
            lines.push(strings.format(ShellText::UnsavedLead, &[("name", &name)]));
            let buttons = &[ShellText::Save, ShellText::Discard, ShellText::Cancel];
            (ShellText::UnsavedTitle, buttons)
        } else if running.is_empty() {
            // What was asked about has ended, so there is nothing left to ask.
            self.proceed(ctx, then);
            return;
        } else {
            let buttons = &[ShellText::CloseAnyway, ShellText::Cancel];
            (ShellText::RunningTitle, buttons)
        };
        let title = strings.text(title);
        let labels: Vec<&str> = buttons.iter().map(|&text| strings.text(text)).collect();
        let escape = Some(labels.len() - 1);
        match show_dialog(ctx, "unsaved_dialog", title, &lines, &labels, escape) {
            DialogAnswer::Open => self.closing = Some(Closing::Asking(then)),
            DialogAnswer::Button(chosen) => match buttons.get(chosen) {
                Some(ShellText::Save) => self.save_then(then),
                Some(ShellText::Discard | ShellText::CloseAnyway) => self.proceed(ctx, then),
                _ => {}
            },
        }
    }

    /// Saves the project, asking where when it has no file, and goes on once it is written.
    fn save_then(&mut self, then: Then) {
        let save = CommandId::parse(CMD_SAVE).expect("a built-in command id is valid");
        match self.core.engine.run(&save, &ParamValues::new(), None) {
            Ok(Ran::Job(job)) => self.closing = Some(Closing::Saving(job, then)),
            Ok(Ran::Done) => {}
            Err(CommandError::NoPath) => {
                if self.picking() {
                    // The question stays until the picker that is open has answered.
                    self.message = Some(self.core.strings.text(ShellText::PickerOpen).to_owned());
                    self.closing = Some(Closing::Asking(then));
                    return;
                }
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
                let kinds = file_kinds(&self.core.strings, &extensions);
                let pick = dialogs.pick_save(title, &kinds, &suggested);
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
                } else if self
                    .core
                    .engine
                    .jobs()
                    .iter()
                    .any(|info| info.id == job && info.state == JobState::Done)
                {
                    // The project changed while it was written, so the question comes again.
                    self.closing = Some(Closing::Asking(then));
                }
                // A failed save leaves the window open; the status bar says why.
            }
            other => self.closing = other,
        }
    }

    /// Takes in the end of the job that reads another project.
    fn finish_open(&mut self) {
        // A question that is open is answered first.
        if self.closing.is_some() {
            return;
        }
        let Some((job, command, params)) = self.opening.take() else {
            return;
        };
        let mut jobs = self.core.engine.jobs().iter();
        match jobs.find(|info| info.id == job).map(|info| &info.state) {
            Some(JobState::Running) => self.opening = Some((job, command, params)),
            // The recovered project takes the open one's place, so the other runs are left for
            // the next start.
            Some(JobState::Done) if command.to_string() == CMD_RECOVER => self.recovery = None,
            // The open project changed while the other one was read.
            Some(JobState::Failed(why)) if *why == CommandError::UnsavedChanges.message() => {
                self.closing = Some(Closing::Asking(Then::Run { command, params }));
            }
            _ => {}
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
    fn tell_ended_jobs(&mut self) {
        for job in self.core.engine.jobs().iter() {
            if job.state == JobState::Done
                && let Some(said) = job.said.first()
                && self.told.insert(job.id)
            {
                self.message = Some(self.core.strings.message(said));
            }
            if job.state == JobState::Done
                && job.command.to_string() == CMD_SAVE_PRINT
                && self.told.insert(job.id)
            {
                let document = self.core.engine.session().editor().document();
                if let Some((plate, _)) = slice_step(document)
                    && let Some(said) =
                        status::saved_print(&self.core.strings, &self.core.engine.slice(plate))
                {
                    self.message = Some(said);
                }
            }
            if let JobState::Failed(why) = &job.state
                && self.told.insert(job.id)
            {
                let why = self.core.strings.message(why);
                if [CMD_SAVE, CMD_SAVE_AS].contains(&job.command.to_string().as_str()) {
                    self.failed_save = Some(why.clone());
                }
                self.message = Some(why);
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
        if self.core.preferences.remote.on {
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

/// The hint of the Select tool, with the buttons that `navigation` turns and moves the view by.
fn select_hint(strings: &Strings, navigation: &NavigationMap) -> String {
    let button = |action| {
        let button = navigation.gesture(action).map(|gesture| gesture.button);
        let text = match button {
            Some(PointerButton::Primary) => ShellText::ButtonLeft,
            Some(PointerButton::Middle) => ShellText::ButtonMiddle,
            _ => ShellText::ButtonRight,
        };
        strings.text(text)
    };
    let moves = button(NavAction::Pan).to_lowercase();
    let turns = button(NavAction::Orbit);
    strings.format(ShellText::SelectHint, &[("turn", turns), ("move", &moves)])
}

/// Brings the window back when it is minimized, which is the one change made to its state.
fn restore(ctx: &egui::Context) {
    if ctx.input(|input| input.viewport().minimized) == Some(true) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    }
}

/// Refuses a close request and shows the window, which holds the question to answer.
fn hold_open(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
    restore(ctx);
}

/// How many hand edits a refused save of a print file would leave out, when `why` refused it for
/// that.
fn lost_edits(why: &Message) -> Option<i64> {
    match why.key().to_string().as_str() {
        "slice.lost_edit" => Some(1),
        "slice.lost_edits" => match why.args().get(&built_in_name("count")) {
            Some(&Value::Int(count)) => Some(count),
            _ => None,
        },
        _ => None,
    }
}

/// A number of bytes in the largest decimal unit that keeps it at one or more.
fn size_text(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes >= 1e9 {
        format!("{:.1} GB", bytes / 1e9)
    } else if bytes >= 1e6 {
        format!("{:.1} MB", bytes / 1e6)
    } else {
        format!("{:.0} KB", bytes / 1e3)
    }
}

fn save_settings(file: &SettingsFile, body: serde_json::Map<String, serde_json::Value>) {
    if let Err(error) = file.save(body) {
        tracing::warn!(%error, "a settings file could not be saved");
    }
}

/// The default layout of each workspace.
fn default_slots() -> [Slots; 3] {
    let panel = |id: &str| PanelId::parse(id).expect("a built-in panel id is valid");
    let mut bottom = vec![panel("lists.tasks")];
    if cfg!(feature = "profile") {
        bottom.push(panel("profiler.main"));
    }
    let with_issues = [vec![panel("lists.issues")], bottom].concat();
    let graph = panel("graph.view");
    let mut prepare_bottom = with_issues.clone();
    prepare_bottom.insert(2, graph.clone());
    let prepare = Slots {
        left: Vec::new(),
        centre: vec![panel(VIEW_PANEL)],
        bottom: prepare_bottom,
        right: vec![
            vec![panel("lists.objects"), panel("lists.history")],
            vec![panel("lists.steps")],
            vec![panel(shell_mod::PANEL_PROPERTIES)],
        ],
        shares: [0.0, 0.74, 0.26],
        added_closed: vec![graph.clone()],
        ..Slots::default()
    };
    let mut support_bottom = vec![panel("lists.issues"), panel("support.edits"), graph.clone()];
    if cfg!(feature = "profile") {
        support_bottom.push(panel("profiler.main"));
    }
    let support = Slots {
        left: Vec::new(),
        centre: vec![panel(VIEW_PANEL)],
        bottom: support_bottom,
        right: vec![vec![
            panel("support.rules"),
            panel(shell_mod::PANEL_PROPERTIES),
        ]],
        shares: [0.0, 0.74, 0.26],
        closed: vec![graph.clone()],
        ..Slots::default()
    };
    let mut with_peel = with_issues.clone();
    with_peel.insert(1, panel("preview.peel"));
    with_peel.insert(3, graph.clone());
    let preview = Slots {
        left: vec![vec![panel("preview.layer")]],
        centre: vec![panel(VIEW_PANEL)],
        bottom: with_peel,
        right: vec![
            vec![panel("preview.settings")],
            vec![panel("preview.summary")],
        ],
        shares: [0.26, 0.48, 0.26],
        closed: vec![graph],
        ..Slots::default()
    };
    [prepare, support, preview]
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
    fn start_frame(&mut self) {
        let wait = self.pacer.wait(Instant::now(), FRAME_INTERVAL);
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
            app.logic(ctx);
            if app.should_close() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.app.is_none() {
            return;
        }
        // The toolkit runs this once for every pass of a frame it draws; the frame starts at the
        // first.
        let frame = ui.ctx().cumulative_frame_nr();
        if self.started_frame != Some(frame) {
            self.started_frame = Some(frame);
            self.start_frame();
        }
        if let Some(app) = &mut self.app {
            app.frame(ui);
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
        .with_inner_size(WINDOW_SIZE)
        .with_min_inner_size(SMALLEST_WINDOW_SIZE);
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
