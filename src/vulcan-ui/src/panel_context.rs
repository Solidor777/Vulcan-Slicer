// SPDX-License-Identifier: GPL-3.0-only
//! What a panel view is given each frame: the engine to read, and the effects it asks for.
//!
//! A view never changes the engine while it draws. It queues effects, and the window applies
//! them after the frame.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};

use eframe::egui_wgpu::RenderState;
use glam::DAffine3;
use vulcan_cmd::engine::Engine;
use vulcan_cmd::ghosts::{HoleAsk, HoleGhost};
use vulcan_cmd::slice::LostEdit;
use vulcan_cmd::slice::{AllLayers, BodyState, SeenLayer, SliceInfo, SliceState, SlicedBody};
use vulcan_cmd::supports::ghost::{Ghost, GhostAsk};
use vulcan_cmd::{
    Balance, CommandId, IssueList, JobId, Jobs, LayerHeights, ListRow, MeshFacts, PanelId,
    Platform, Problem, Session,
};
use vulcan_geom::{Box3, Mesh, Spot};
use vulcan_graph::eval::Evaluator;
use vulcan_graph::{GestureId, Message, ObjectId, ParamValues};
use vulcan_profile::Library;
use vulcan_task::Pool;

use crate::dock::Workspace;
use crate::{GraphUiMod, NavigationMap, Strings, asks, labels, menu};

/// One change a panel asks the window to make.
#[derive(Debug, PartialEq)]
pub(crate) enum PanelEffect {
    /// Run a command with the given settings.
    Run {
        /// The command.
        command: CommandId,
        /// Its settings.
        params: ParamValues,
        /// The drag the run belongs to, so that one drag is one history entry.
        gesture: Option<GestureId>,
    },
    /// Run a command as its menu entry does, with the settings already known: only the others are
    /// asked for.
    Invoke(CommandId, ParamValues),
    /// Revert what a drag has done.
    CancelGesture(GestureId),
    /// Stop a running job.
    CancelJob(JobId),
    /// Work out the ghost of a change to the supports of a model, or take the ghost away.
    AskGhost(ObjectId, Option<GhostAsk>),
    /// Work out the ghost of a drain hole in a model, or take the ghost away.
    AskHole(ObjectId, Option<HoleAsk>),
    /// Make the meshes with their skin of a model that are not made yet.
    AskSkin(ObjectId),
    /// Draw the layers beside the one looked at on a plate, at these offsets from it.
    LookNear(ObjectId, Vec<i32>),
    /// Build the body the slice of a plate cures, or free it.
    WantBody(ObjectId, bool),
    /// Show a workspace with this panel in sight: not hidden and the open tab of its group.
    Reveal(Workspace, PanelId),
}

/// The first plate of the project.
pub(crate) fn plate_of(session: &Session) -> ObjectId {
    vulcan_cmd::plate::first_plate(session.editor().document())
}

/// What every panel reads, the same for all of them in one frame.
#[derive(Clone, Copy)]
pub(crate) struct PanelEnv<'a> {
    pub(crate) engine: &'a Engine,
    pub(crate) strings: &'a Strings,
    pub(crate) navigation: &'a NavigationMap,
    pub(crate) toggles: &'a BTreeMap<CommandId, PanelId>,
    pub(crate) graph: &'a GraphUiMod,
    pub(crate) platform: Platform,
    pub(crate) gpu: Option<&'a RenderState>,
    pub(crate) keys_blocked: bool,
    pub(crate) recent: &'a [PathBuf],
}

impl<'a> PanelEnv<'a> {
    pub(crate) fn session(&self) -> &'a Session {
        self.engine.session()
    }

    /// Why the menu entry of `command` cannot run now, `None` while it can.
    pub(crate) fn disabled_reason(&self, command: &CommandId) -> Option<Message> {
        let session = self.session();
        let given = self.graph.offered(command, session);
        session
            .disabled_reason_for(command, &given)
            .or_else(|| asks::no_other_model(session, command))
    }
}

/// The selection that a right click on `node` leaves: a selection that holds it stays, with
/// `node` last, which makes it the one single-object commands act on; else `node` alone.
pub(crate) fn right_clicked(selected: &[ObjectId], node: ObjectId) -> Vec<ObjectId> {
    if !selected.contains(&node) {
        return vec![node];
    }
    let others = selected.iter().copied().filter(|&id| id != node);
    others.chain([node]).collect()
}

/// Lays out rows in an area that scrolls both ways when they do not fit.
pub(crate) fn scrolled_rows<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .min_scrolled_width(0.0)
        .min_scrolled_height(0.0)
        .show(ui, add)
        .inner
}

/// Scrolls to a widget that has just taken the keyboard focus.
pub(crate) fn follow_focus(response: &egui::Response) {
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
}

/// Draws the menu entry of a command and says whether it was chosen; nothing for a command that
/// is not registered.
pub(crate) fn command_entry(ui: &mut egui::Ui, env: PanelEnv<'_>, command: &CommandId) -> bool {
    let session = env.session();
    let registry = session.registry();
    let Some(def) = registry.command(command) else {
        return false;
    };
    let text = labels::command_text(env.strings, registry, env.toggles, def);
    let action = vulcan_cmd::Action::Command(command.clone());
    let shortcut = labels::shortcut_text(session, &action, env.platform);
    let reason = env
        .disabled_reason(command)
        .map(|message| env.strings.message(&message));
    let look = menu::EntryLook {
        text: &text,
        shortcut: shortcut.as_deref(),
        enabled: reason.is_none(),
        check: None,
        reason: reason.as_deref(),
        gutter: false,
    };
    menu::entry(ui, &look)
}

/// Where the keyboard stands for one panel.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PaneFocus {
    /// The panel holds the keyboard focus.
    pub(crate) focused: bool,
    /// The panel is asked to take the focus.
    pub(crate) requested: bool,
}

/// What a panel view reads and asks for while it draws.
pub struct PanelContext<'a> {
    env: PanelEnv<'a>,
    panel: &'a PanelId,
    focus: PaneFocus,
    effects: &'a mut Vec<PanelEffect>,
}

impl<'a> PanelContext<'a> {
    pub(crate) fn new(
        env: PanelEnv<'a>,
        panel: &'a PanelId,
        focus: PaneFocus,
        effects: &'a mut Vec<PanelEffect>,
    ) -> PanelContext<'a> {
        PanelContext {
            env,
            panel,
            focus,
            effects,
        }
    }

    #[cfg(any(test, feature = "profile"))]
    pub(crate) fn env(&self) -> PanelEnv<'a> {
        self.env
    }

    /// The projects opened or saved lately, newest first.
    pub fn recent(&self) -> &'a [PathBuf] {
        self.env.recent
    }

    /// The panel being drawn.
    pub fn panel(&self) -> &PanelId {
        self.panel
    }

    /// The open project, the selection and the registry.
    pub fn session(&self) -> &'a Session {
        self.env.session()
    }

    /// The results of the steps.
    pub fn evaluator(&self) -> &'a Evaluator {
        self.env.engine.evaluator()
    }

    /// The hand edits that found no place, over all models.
    pub(crate) fn lost_edits(&self) -> Vec<LostEdit> {
        self.env.engine.lost_edits()
    }

    /// The plate the panels are about.
    fn plate(&self) -> ObjectId {
        plate_of(self.session())
    }

    /// All that can spoil the print of the plate.
    pub(crate) fn issues(&self) -> Arc<IssueList> {
        self.env.engine.issues(self.plate())
    }

    /// The list of what is wrong with the project and the plate, as it is shown.
    pub(crate) fn list_rows(&self) -> Vec<ListRow> {
        self.env.engine.list_rows(self.plate())
    }

    /// The layer heights of the issues and of the layer views.
    pub(crate) fn layer_heights(&self) -> LayerHeights {
        self.env.engine.layer_heights(self.plate())
    }

    /// Where the weight of the models on the plate falls, once they are weighed.
    pub(crate) fn balance(&self) -> Option<Arc<Balance>> {
        self.env.engine.balance(self.plate())
    }

    /// The jobs, running and ended.
    pub fn jobs(&self) -> &'a Jobs {
        self.env.engine.jobs()
    }

    /// What is wrong with the project now.
    pub fn problems(&self) -> Vec<Problem> {
        self.env.engine.problems()
    }

    /// The hull and the open edges of `mesh`, or none while they are being worked out.
    pub fn mesh_facts(&self, mesh: &Arc<Mesh>) -> Option<Arc<MeshFacts>> {
        self.env.engine.mesh_facts(mesh)
    }

    /// The box around the model as it is shown, in world millimetres, or none when it has no
    /// shape.
    pub fn world_box(&self, model: ObjectId) -> Option<Box3> {
        self.env.engine.world_box(model)
    }

    /// The saved and built-in profiles of machines and resins.
    pub fn library(&self) -> MutexGuard<'a, Library> {
        self.env.engine.library()
    }

    /// What is known about the slice of the project's plate.
    pub fn slice(&self) -> SliceInfo {
        self.env.engine.slice(self.plate())
    }

    /// The picture of all layers of the last slice of the project's plate.
    pub(crate) fn all_layers(&self) -> Option<Arc<AllLayers>> {
        self.env.engine.all_layers(self.plate())
    }

    /// The last picture of a layer of the project's plate that was asked for and is drawn.
    pub fn seen_layer(&self) -> Option<Arc<SeenLayer>> {
        self.env.engine.seen_layer(self.plate())
    }

    /// The picture of the layer `offset` layers from the one of [`PanelContext::seen_layer`], when
    /// [`PanelContext::look_near`] asked for it and it is drawn.
    pub(crate) fn seen_near(&self, offset: i32) -> Option<Arc<SeenLayer>> {
        self.env.engine.seen_near(self.plate(), offset)
    }

    /// Queues asking for the pictures of the layers `offsets` from the one shown, as
    /// [`Engine::look_near`] takes them.
    pub(crate) fn look_near(&mut self, offsets: Vec<i32>) {
        self.effects
            .push(PanelEffect::LookNear(self.plate(), offsets));
    }

    /// The body the slice of the project's plate cures, once built.
    pub(crate) fn sliced_body(&self) -> Option<Arc<SlicedBody>> {
        self.env.engine.sliced_body(self.plate())
    }

    /// How far that body is.
    pub(crate) fn body_state(&self) -> BodyState {
        self.env.engine.body_state(self.plate())
    }

    /// Queues asking for that body when `wanted`, and freeing those of plates that are not
    /// shown, when that changes what is held.
    pub(crate) fn want_body(&mut self, wanted: bool) {
        let plate = self.plate();
        let engine = self.env.engine;
        // A body of a slice that no longer fits is held on, and nothing new is built for it.
        let ready = engine.slice(plate).state == SliceState::Ready;
        let build = wanted && ready && !engine.holds_body(plate);
        if build || engine.holds_other_body(plate) {
            self.effects.push(PanelEffect::WantBody(plate, build));
        }
    }

    /// The last ghost of a change to supports that was worked out.
    pub fn ghost(&self) -> Option<Arc<Ghost>> {
        self.env.engine.ghost()
    }

    /// The last ghost of a drain hole that was worked out.
    pub fn hole_ghost(&self) -> Option<Arc<HoleGhost>> {
        self.env.engine.hole_ghost()
    }

    /// Where the imported coordinates of `model` would go if its place `here` were attached to the
    /// place `there` of the model `to`.
    pub(crate) fn attach_ghost(
        &self,
        model: ObjectId,
        here: &Spot,
        to: ObjectId,
        there: &Spot,
    ) -> DAffine3 {
        self.env.engine.attach_ghost(model, here, to, there)
    }

    /// The models that shape another one and are not printed.
    pub fn tools(&self) -> &'a BTreeSet<ObjectId> {
        self.env.engine.tools()
    }

    /// The workers that slow work of a panel goes to, so that the interface does not wait.
    pub fn pool(&self) -> &'a Pool {
        self.env.engine.pool()
    }

    /// The GPU to draw with, or `None` when there is none or it failed.
    pub fn gpu(&self) -> Option<&'a RenderState> {
        self.env.gpu
    }

    /// The texts of the interface.
    pub fn strings(&self) -> &'a Strings {
        self.env.strings
    }

    /// The mouse drags and wheel of the view.
    pub fn navigation(&self) -> &'a NavigationMap {
        self.env.navigation
    }

    /// The platform whose keys and names are shown.
    pub fn platform(&self) -> Platform {
        self.env.platform
    }

    /// Queues showing `workspace` with `panel` in sight.
    pub(crate) fn reveal(&mut self, workspace: Workspace, panel: PanelId) {
        self.effects.push(PanelEffect::Reveal(workspace, panel));
    }

    /// Queues a run of `command`. Runs that share a `gesture` are one history entry.
    pub fn run_command(
        &mut self,
        command: CommandId,
        settings: ParamValues,
        gesture: Option<GestureId>,
    ) {
        self.effects.push(PanelEffect::Run {
            command,
            params: settings,
            gesture,
        });
    }

    /// Queues a run of `command` as its menu entry runs it.
    pub fn invoke(&mut self, command: CommandId) {
        self.invoke_with(command, ParamValues::new());
    }

    /// Queues a run of `command` with the settings `given`. The settings it still needs are asked
    /// for, as its menu entry asks for them.
    pub(crate) fn invoke_with(&mut self, command: CommandId, given: ParamValues) {
        self.effects.push(PanelEffect::Invoke(command, given));
    }

    /// Queues reverting what the drag `gesture` has done.
    pub fn cancel_gesture(&mut self, gesture: GestureId) {
        self.effects.push(PanelEffect::CancelGesture(gesture));
    }

    /// Queues stopping the job `id`.
    pub fn cancel_job(&mut self, id: JobId) {
        self.effects.push(PanelEffect::CancelJob(id));
    }

    /// Queues working out the ghost of a change to the supports of `model`; `None` takes the ghost
    /// away.
    pub fn ask_ghost(&mut self, model: ObjectId, ask: Option<GhostAsk>) {
        self.effects.push(PanelEffect::AskGhost(model, ask));
    }

    /// Queues working out the ghost of a drain hole in `model`; `None` takes the ghost away.
    pub fn ask_hole(&mut self, model: ObjectId, ask: Option<HoleAsk>) {
        self.effects.push(PanelEffect::AskHole(model, ask));
    }

    /// The meshes with their skin of the bodies of `model` that are made, and queues making the
    /// others.
    pub fn skinned(&mut self, model: ObjectId) -> Vec<Option<Arc<Mesh>>> {
        self.effects.push(PanelEffect::AskSkin(model));
        self.env.engine.made_skins(model)
    }

    /// Draws the menu entry of `command` and invokes it when chosen.
    pub fn command_menu_item(&mut self, ui: &mut egui::Ui, command: &CommandId) {
        if command_entry(ui, self.env, command) {
            self.invoke(command.clone());
        }
    }

    pub(crate) fn keys_blocked(&self) -> bool {
        self.env.keys_blocked
    }

    /// Whether this panel holds the keyboard focus.
    pub fn has_panel_focus(&self) -> bool {
        self.focus.focused
    }

    /// Whether the panel is asked to take the focus; true once.
    pub fn take_focus_request(&mut self) -> bool {
        std::mem::take(&mut self.focus.requested)
    }
}
