// SPDX-License-Identifier: GPL-3.0-only
//! The session: the one open project, what is selected and shown in it, and the registry and
//! key bindings it is worked with. It runs the commands.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use crate::checks::CheckState;
use crate::clip::Clip;
use crate::command::{SessionChanges, plain};
use crate::{
    Action, CommandBody, CommandContext, CommandDef, CommandError, CommandId, CommandStatus,
    IssueKind, IssueList, JobFinish, JobStart, JobWork, KeyLimit, Keymap, KeymapConflict,
    LayerHeights, Platform, Registry, Selection, Shapes,
};
use vulcan_geom::Spot;
use vulcan_geom::view::{CameraPose, ViewCamera};
use vulcan_graph::eval::SavedSupports;
use vulcan_graph::project::{LoadWarning, ViewState};
use vulcan_graph::{Editor, GestureId, Message, ObjectId, ParamValues};
use vulcan_io::MeshStore;

/// What a command asks of the engine's evaluator, which it cannot reach itself.
#[derive(Debug)]
pub(crate) enum Request {
    /// The supports the opened project's file holds.
    Saved(Vec<SavedSupports>),
    /// Stop the run of a step of a model.
    Stop(ObjectId, ObjectId),
    /// Run a stopped step of a model again.
    RunAgain(ObjectId, ObjectId),
}

/// The supports chosen under one model, each by the spot of one of its tips, and the chosen fins,
/// each by the spots of its ends.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SupportSelection {
    /// The model they stand under.
    pub model: Option<ObjectId>,
    /// The spots of the chosen tips, in the model's imported coordinates.
    pub spots: Vec<Spot>,
    /// The ends of the chosen fins, in the model's imported coordinates.
    pub fins: Vec<[Spot; 2]>,
}

/// The order of a list of issues.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IssueSort {
    /// From the plate up.
    #[default]
    Layer,
    /// The largest first, among sizes of one unit.
    Size,
    /// By what they are.
    Kind,
}

impl IssueSort {
    /// Every order.
    pub const ALL: [IssueSort; 3] = [IssueSort::Layer, IssueSort::Size, IssueSort::Kind];

    /// The order's choice in `issue.sort` and in what outside programs read.
    pub fn choice_id(self) -> &'static str {
        match self {
            IssueSort::Layer => "layer",
            IssueSort::Size => "size",
            IssueSort::Kind => "kind",
        }
    }
}

/// Which issues the list shows, and in what order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IssueView {
    /// The one kind shown; none for all of them.
    pub kind: Option<IssueKind>,
    /// The order of the rows.
    pub sort: IssueSort,
    /// Whether the small overhangs each have a row, instead of one for them all.
    pub show_small: bool,
}

/// What the graph of the layers shows, and what a view that colours the model by layer reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PeelValue {
    /// The estimated pull of a layer on the film.
    #[default]
    Pull,
    /// The cured area.
    Area,
    /// The change of area against the layer below.
    Growth,
    /// How far the middle moves against the layer below.
    Shift,
    /// The change of area and the shift together.
    Risk,
}

impl PeelValue {
    /// Every value.
    pub const ALL: [PeelValue; 5] = [
        PeelValue::Pull,
        PeelValue::Area,
        PeelValue::Growth,
        PeelValue::Shift,
        PeelValue::Risk,
    ];

    /// The value's choice in `preview.peel_shows`.
    pub fn choice_id(self) -> &'static str {
        match self {
            PeelValue::Pull => "pull",
            PeelValue::Area => "area",
            PeelValue::Growth => "growth",
            PeelValue::Shift => "shift",
            PeelValue::Risk => "risk",
        }
    }
}

/// What the Summary panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SummaryPage {
    /// The numbers of the print.
    #[default]
    Summary,
    /// The table of the layers.
    Table,
    /// The picture of all layers.
    AllLayers,
}

impl SummaryPage {
    /// Every page.
    pub const ALL: [SummaryPage; 3] = [
        SummaryPage::Summary,
        SummaryPage::Table,
        SummaryPage::AllLayers,
    ];

    /// The page's choice in `preview.summary_shows`.
    pub fn choice_id(self) -> &'static str {
        match self {
            SummaryPage::Summary => "summary",
            SummaryPage::Table => "table",
            SummaryPage::AllLayers => "all_layers",
        }
    }
}

/// What the layer picture compares the layer looked at with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayerCompare {
    /// Nothing: the layer is shown alone.
    #[default]
    Nothing,
    /// The layer below.
    Below,
    /// The layer above.
    Above,
    /// The layers below and above.
    Both,
    /// What the layer and both its neighbours cure.
    Shared,
    /// Several layers below and above, fainter the further they are.
    Onion,
    /// Another layer beside this one.
    Split,
}

impl LayerCompare {
    /// The comparison's choice in `preview.compare`.
    pub fn choice_id(self) -> &'static str {
        match self {
            LayerCompare::Nothing => "none",
            LayerCompare::Below => "below",
            LayerCompare::Above => "above",
            LayerCompare::Both => "both",
            LayerCompare::Shared => "shared",
            LayerCompare::Onion => "onion",
            LayerCompare::Split => "split",
        }
    }
}

/// An outline the layer picture draws over the layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerOutline {
    /// A box round each piece.
    Bounds,
    /// A box round all that the layer cures.
    LayerBox,
    /// A box round all that the layers of the sliced print cure.
    PrintBox,
    /// The border of each piece.
    Pieces,
    /// The border of each hollow.
    Hollows,
    /// The middle of each piece.
    Middles,
    /// The smallest circle round each piece.
    Circles,
    /// Triangles that fill each piece.
    Triangles,
}

impl LayerOutline {
    /// Every outline, in the order of the discriminants.
    pub const ALL: [LayerOutline; 8] = [
        LayerOutline::Bounds,
        LayerOutline::LayerBox,
        LayerOutline::PrintBox,
        LayerOutline::Pieces,
        LayerOutline::Hollows,
        LayerOutline::Middles,
        LayerOutline::Circles,
        LayerOutline::Triangles,
    ];

    /// The outline's choice in `preview.outlines`.
    pub fn choice_id(self) -> &'static str {
        match self {
            LayerOutline::Bounds => "bounds",
            LayerOutline::LayerBox => "layer_box",
            LayerOutline::PrintBox => "print_box",
            LayerOutline::Pieces => "pieces",
            LayerOutline::Hollows => "hollows",
            LayerOutline::Middles => "middles",
            LayerOutline::Circles => "circles",
            LayerOutline::Triangles => "triangles",
        }
    }
}

/// What the layer picture shows in place of the greys of the layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayerFilter {
    /// The greys as they are.
    #[default]
    None,
    /// The pixels at the borders.
    Edges,
    /// How far each pixel is from the border.
    Distance,
    /// The middle lines of the pieces.
    Skeleton,
}

impl LayerFilter {
    /// Every filter.
    pub const ALL: [LayerFilter; 4] = [
        LayerFilter::None,
        LayerFilter::Edges,
        LayerFilter::Distance,
        LayerFilter::Skeleton,
    ];

    /// The filter's choice in `preview.filter`.
    pub fn choice_id(self) -> &'static str {
        match self {
            LayerFilter::None => "none",
            LayerFilter::Edges => "edges",
            LayerFilter::Distance => "distance",
            LayerFilter::Skeleton => "skeleton",
        }
    }
}

/// How the layer picture shows a layer. All of it starts off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerView {
    /// What the layer is compared with.
    pub compare: LayerCompare,
    /// The layers of an onion skin, the one looked at among them, or the offset of the other
    /// layer of a split; 0 for the usual one.
    pub compare_layers: i32,
    /// Which outlines are drawn, in the order of [`LayerOutline::ALL`].
    pub outlines: [bool; 8],
    /// What is shown in place of the greys.
    pub filter: LayerFilter,
    /// Whether the picture is turned a quarter clockwise.
    pub turned: bool,
    /// Whether the picture is flipped left to right, after any turn.
    pub flipped: bool,
    /// Whether rulers and a scale bar are drawn.
    pub rulers: bool,
    /// Whether the map of the whole layer is drawn.
    pub map: bool,
    /// Whether clicks measure.
    pub measuring: bool,
}

impl LayerView {
    /// Whether `outline` is drawn.
    pub fn shows(self, outline: LayerOutline) -> bool {
        self.outlines[outline as usize]
    }
}

/// What a command chose among the supports, the issues, the values of the layers and the view of
/// the layer picture, held until it has succeeded.
#[derive(Debug, Default)]
struct Chosen {
    supports: Option<SupportSelection>,
    /// The issue gone to, or none where it is closed.
    issue: Option<Option<(String, usize)>>,
    issue_view: Option<IssueView>,
    peel_value: Option<PeelValue>,
    summary_page: Option<SummaryPage>,
    layer_view: Option<LayerView>,
    clip: Option<Clip>,
}

/// One open project and what is done with it.
#[derive(Debug)]
pub struct Session {
    /// What commands, kinds and panels exist.
    registry: Arc<Registry>,
    /// The project's records and history.
    editor: Editor,
    /// A number that differs for each project the session has held.
    project: u64,
    /// The project's file, once it has one.
    path: Option<PathBuf>,
    /// What could not be read when the project was opened.
    load_warnings: Vec<LoadWarning>,
    /// What waits for the engine.
    requests: Mutex<Vec<Request>>,
    /// The supports a save of the project writes, as the engine last gave them.
    results: Vec<SavedSupports>,
    /// The selected objects.
    selection: Selection,
    /// The selected step.
    selected_step: Option<ObjectId>,
    /// The steps of the last paste, while nothing has been chosen since.
    pasted: Vec<ObjectId>,
    /// The camera poses, shown steps and open folds.
    view: ViewState,
    /// The chosen supports.
    supports: SupportSelection,
    /// The issue gone to last, as its key and its place in the list it was chosen from.
    issue: Option<(String, usize)>,
    /// Which issues the list shows, and in what order.
    issue_view: IssueView,
    /// The value of the layers that is shown.
    peel_value: PeelValue,
    /// What the Summary panel shows.
    summary_page: SummaryPage,
    /// How the layer picture shows a layer.
    layer_view: LayerView,
    /// The issues of the plate, as the engine gave them to the command that is running.
    found_issues: Arc<IssueList>,
    /// The layer heights of those issues and of the views.
    found_heights: LayerHeights,
    /// Those of the issues, each a model and a kind, that a problem of the model tells of.
    found_told: BTreeSet<(ObjectId, IssueKind)>,
    /// What was copied or cut last.
    clip: Option<Clip>,
    /// What the running command chose.
    chosen: Mutex<Chosen>,
    /// What the last run that succeeded had to tell.
    said: Vec<Message>,
    /// The key bindings.
    keymap: Keymap,
    /// The default shortcuts that lost their chord to an earlier registration.
    keymap_conflicts: Vec<KeymapConflict>,
}

impl Session {
    /// A session with a new, empty project and the default key bindings.
    pub fn new(registry: Arc<Registry>) -> Session {
        let (keymap, keymap_conflicts) = Keymap::from_registry(&registry, Platform::current());
        for conflict in &keymap_conflicts {
            tracing::warn!(
                chord = %conflict.chord,
                kept = ?conflict.kept,
                dropped = ?conflict.dropped,
                "two default shortcuts share a chord; the first registered keeps it"
            );
        }
        let editor = Editor::new(Arc::clone(registry.catalog()));
        Session {
            registry,
            editor,
            project: 0,
            path: None,
            load_warnings: Vec::new(),
            requests: Mutex::default(),
            results: Vec::new(),
            selection: Selection::new(),
            selected_step: None,
            pasted: Vec::new(),
            view: ViewState::default(),
            supports: SupportSelection::default(),
            issue: None,
            issue_view: IssueView::default(),
            peel_value: PeelValue::default(),
            summary_page: SummaryPage::default(),
            layer_view: LayerView::default(),
            found_issues: Arc::new(IssueList {
                state: CheckState::NoPrinter,
                issues: Vec::new(),
                unchecked: Vec::new(),
            }),
            found_heights: LayerHeights::default(),
            found_told: BTreeSet::new(),
            clip: None,
            chosen: Mutex::default(),
            said: Vec::new(),
            keymap,
            keymap_conflicts,
        }
    }

    /// What the last run that succeeded had to tell besides doing what was asked.
    pub fn said(&self) -> &[Message] {
        &self.said
    }

    /// What commands, kinds and panels exist.
    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    /// The project's records and history.
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    /// The project's records and history, for changes a command makes.
    pub(crate) fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }

    /// The number of the open project: a new one each time a project is created or opened.
    pub fn project(&self) -> u64 {
        self.project
    }

    /// Makes the project of `editor` the open one, with a new project number and nothing
    /// selected.
    pub fn set_project(
        &mut self,
        editor: Editor,
        path: Option<PathBuf>,
        view: ViewState,
        load_warnings: Vec<LoadWarning>,
    ) {
        self.editor = editor;
        self.project += 1;
        self.path = path;
        self.load_warnings = load_warnings;
        self.requests = Mutex::default();
        self.results = Vec::new();
        self.selection = Selection::new();
        self.selected_step = None;
        self.pasted.clear();
        self.view = view;
        self.supports = SupportSelection::default();
        self.issue = None;
        self.clip = None;
        self.prune();
    }

    /// The chosen supports.
    pub fn supports(&self) -> &SupportSelection {
        &self.supports
    }

    /// The key of the chosen issue: the one gone to last.
    pub fn issue(&self) -> Option<&str> {
        self.issue.as_ref().map(|(key, _)| key.as_str())
    }

    /// The chosen issue's key, with its place in the list it was chosen from.
    pub(crate) fn chosen_issue(&self) -> Option<&(String, usize)> {
        self.issue.as_ref()
    }

    /// Which issues the list shows, and in what order.
    pub fn issue_view(&self) -> IssueView {
        self.issue_view
    }

    /// Shows the issues as `view` says once the running command has succeeded.
    pub(crate) fn choose_issue_view(&self, view: IssueView) {
        let mut chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.issue_view = Some(view);
    }

    /// The value of the layers that is shown.
    pub fn peel_value(&self) -> PeelValue {
        self.peel_value
    }

    /// Shows the value `value` of the layers once the running command has succeeded.
    pub fn choose_peel_value(&self, value: PeelValue) {
        let mut chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.peel_value = Some(value);
    }

    /// What the Summary panel shows.
    pub fn summary_page(&self) -> SummaryPage {
        self.summary_page
    }

    /// Shows `page` in the Summary panel once the running command has succeeded.
    pub fn choose_summary_page(&self, page: SummaryPage) {
        let mut chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.summary_page = Some(page);
    }

    /// How the layer picture shows a layer.
    pub fn layer_view(&self) -> LayerView {
        self.layer_view
    }

    /// Shows the layer as `view` says once the running command has succeeded.
    pub fn choose_layer_view(&self, view: LayerView) {
        let mut chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.layer_view = Some(view);
    }

    /// What was copied or cut last.
    pub(crate) fn clip(&self) -> Option<&Clip> {
        self.clip.as_ref()
    }

    /// Makes `clip` what was copied or cut once the running command has succeeded.
    pub(crate) fn choose_clip(&self, clip: Clip) {
        let mut chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.clip = Some(clip);
    }

    /// Chooses the supports `supports` once the running command has succeeded.
    pub(crate) fn choose_supports(&self, supports: SupportSelection) {
        let mut chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.supports = Some(supports);
    }

    /// Makes `issue` the one gone to once the running command has succeeded.
    pub(crate) fn choose_issue(&self, issue: (String, usize)) {
        let mut chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.issue = Some(Some(issue));
    }

    /// Forgets the chosen issue once the running command has succeeded.
    pub(crate) fn close_issue(&self) {
        let mut chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.issue = Some(None);
    }

    /// Forgets the chosen issue.
    pub(crate) fn forget_issue(&mut self) {
        self.issue = None;
    }

    /// Takes what the command that ran chose, and applies it when the command `succeeded`.
    fn take_chosen(&mut self, succeeded: bool) {
        let chosen = self
            .chosen
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        let chosen = std::mem::take(chosen);
        if succeeded {
            if let Some(supports) = chosen.supports {
                self.supports = supports;
            }
            self.issue = chosen.issue.unwrap_or_else(|| self.issue.take());
            self.clip = chosen.clip.or_else(|| self.clip.take());
            self.issue_view = chosen.issue_view.unwrap_or(self.issue_view);
            self.peel_value = chosen.peel_value.unwrap_or(self.peel_value);
            self.summary_page = chosen.summary_page.unwrap_or(self.summary_page);
            self.layer_view = chosen.layer_view.unwrap_or(self.layer_view);
        }
    }

    /// Takes in the issues that the next command is about.
    pub(crate) fn set_found_issues(
        &mut self,
        issues: Arc<IssueList>,
        heights: LayerHeights,
        told: BTreeSet<(ObjectId, IssueKind)>,
    ) {
        self.found_issues = issues;
        self.found_heights = heights;
        self.found_told = told;
    }

    /// Those of the issues the running command is about that a problem of their model tells of.
    pub(crate) fn found_told(&self) -> &BTreeSet<(ObjectId, IssueKind)> {
        &self.found_told
    }

    /// The layer heights of the issues the running command is about and of the views.
    pub(crate) fn layer_heights(&self) -> LayerHeights {
        self.found_heights
    }

    /// The issues the running command is about.
    pub(crate) fn found_issues(&self) -> &Arc<IssueList> {
        &self.found_issues
    }

    /// Keeps of the chosen supports those whose spot `held` accepts.
    pub(crate) fn keep_supports(&mut self, held: impl Fn(Spot) -> bool) {
        self.supports.spots.retain(|&spot| held(spot));
    }

    /// Gives each chosen fin the ends `held` answers for it, and drops those it answers none for.
    pub(crate) fn follow_fins(&mut self, held: impl Fn([Spot; 2]) -> Option<[Spot; 2]>) {
        let mut fins: Vec<[Spot; 2]> = Vec::new();
        for ends in self.supports.fins.drain(..).filter_map(held) {
            if !fins.contains(&ends) {
                fins.push(ends);
            }
        }
        self.supports.fins = fins;
    }

    /// The file path of the project, if it has one.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Sets the file path of the project.
    pub(crate) fn set_path(&mut self, path: PathBuf) {
        self.path = Some(path);
    }

    /// Leaves `request` for the engine, which takes it when the command has run.
    pub(crate) fn request(&self, request: Request) {
        let mut requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);
        requests.push(request);
    }

    /// Takes what waits for the engine.
    pub(crate) fn take_requests(&mut self) -> Vec<Request> {
        let requests = self
            .requests
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(requests)
    }

    /// The supports a save of the project writes.
    pub(crate) fn results(&self) -> &[SavedSupports] {
        &self.results
    }

    /// Sets the supports a save of the project writes.
    pub(crate) fn set_results(&mut self, results: Vec<SavedSupports>) {
        self.results = results;
    }

    /// What could not be read when the project was opened.
    pub fn load_warnings(&self) -> &[LoadWarning] {
        &self.load_warnings
    }

    /// Drops the warnings of missing meshes, once the project lacks none.
    pub(crate) fn forget_missing_meshes(&mut self) {
        self.load_warnings
            .retain(|warning| !matches!(warning, LoadWarning::MeshMissing(_)));
    }

    /// The selected objects.
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// The selected step.
    pub fn selected_step(&self) -> Option<ObjectId> {
        self.selected_step
    }

    /// The camera poses, shown steps, templates and open folds, as the project file keeps them.
    pub fn view_state(&self) -> &ViewState {
        &self.view
    }

    /// The step each model shows, from model to step. A model not listed shows as usual.
    pub fn shown(&self) -> &BTreeMap<ObjectId, ObjectId> {
        &self.view.shown
    }

    /// The folds drawn open.
    pub fn open_folds(&self) -> &BTreeSet<ObjectId> {
        &self.view.open_folds
    }

    /// The camera looked through.
    pub fn active_camera(&self) -> ViewCamera {
        self.view.active
    }

    /// Where each camera that has been used stands.
    pub fn camera_poses(&self) -> &BTreeMap<ViewCamera, CameraPose> {
        &self.view.cameras
    }

    /// The steps that the last paste made, while nothing has been chosen since.
    pub fn pasted_steps(&self) -> &[ObjectId] {
        &self.pasted
    }

    /// Selects `selection`, without the ids of objects the project does not hold. No step stays
    /// selected: what was selected last is these objects.
    pub fn set_selection(&mut self, selection: Selection) {
        self.choose_in_stead(&selection);
        self.selection = selection;
        self.selected_step = None;
        self.pasted.clear();
        self.prune();
    }

    /// Selects the step `step`, or none.
    pub fn select_step(&mut self, step: Option<ObjectId>) {
        self.selected_step = step;
        self.pasted.clear();
        self.prune();
    }

    /// Makes `model` show `step`, or show as usual with `None`.
    pub fn show_step(&mut self, model: ObjectId, step: Option<ObjectId>) {
        self.put_shown(model, step);
        self.prune();
    }

    /// Replaces the camera poses, shown steps, templates and open folds. It records no history entry and
    /// does not mark the project modified.
    pub fn set_view_state(&mut self, view: ViewState) {
        self.view = view;
        self.prune();
    }

    /// Runs the command `id`.
    ///
    /// `given` is resolved against the command's parameter schema. A quick command finishes here
    /// and returns `None`; edits of one run join one history entry, and runs that share a gesture
    /// join too, while a run with no gesture gets one of its own. A job command returns its work,
    /// for `Jobs::start`. What a quick run asks to change outside the records is applied only
    /// when the run succeeds, and ids of objects that no longer exist are dropped either way.
    pub fn run(
        &mut self,
        id: &CommandId,
        given: &ParamValues,
        gesture: Option<GestureId>,
        shapes: &dyn Shapes,
        meshes: &Arc<MeshStore>,
    ) -> Result<Option<JobWork>, CommandError> {
        vulcan_prof::scope!(crate::CMD, "command");
        let registry = Arc::clone(&self.registry);
        let command = registry
            .command(id)
            .ok_or_else(|| CommandError::UnknownCommand(id.clone()))?;
        if let Some(reason) = self.disabled_reason_for(id, given) {
            return Err(CommandError::Disabled {
                command: id.clone(),
                reason,
            });
        }
        let params = command
            .params
            .resolve(given)
            .map_err(CommandError::Params)?;
        match &command.body {
            CommandBody::Quick(run) => {
                let context = CommandContext::new(self, shapes, id, gesture);
                apply(context, |context| run(context, &params))?;
                Ok(None)
            }
            CommandBody::Job(start) => {
                let job = JobStart {
                    session: self,
                    shapes,
                    meshes,
                };
                start(&job, &params).map(Some)
            }
        }
    }

    /// Runs the finish of a job of the command `command`. Its edits become one history entry of
    /// their own.
    pub fn finish(
        &mut self,
        command: &CommandId,
        finish: JobFinish,
        shapes: &dyn Shapes,
    ) -> Result<(), CommandError> {
        vulcan_prof::scope!(crate::CMD, "finish");
        apply(CommandContext::new(self, shapes, command, None), finish)
    }

    /// Cancels the gesture `gesture`: when the newest history entry was recorded under it, that
    /// entry is reverted and dropped with no redo step. Returns whether an entry was cancelled;
    /// false too when the editor reports the history cannot be reverted.
    pub fn cancel_gesture(&mut self, gesture: GestureId) -> bool {
        let cancelled = self.editor.cancel_gesture(gesture);
        self.prune();
        cancelled.unwrap_or_else(|error| {
            tracing::warn!(%error, "cancelling a gesture failed");
            false
        })
    }

    /// Whether the command `id` can run now. False for an id that is not registered.
    pub fn is_enabled(&self, id: &CommandId) -> bool {
        self.registry
            .command(id)
            .is_some_and(|command| (command.enabled)(self, &ParamValues::new()))
    }

    /// Why the command `id` cannot run now: its declared reason, or a general one. `None`
    /// while it can run and for an id that is not registered.
    pub fn disabled_reason(&self, id: &CommandId) -> Option<Message> {
        self.disabled_reason_for(id, &ParamValues::new())
    }

    /// Why a run of the command `id` with the settings `given` cannot happen now, as
    /// [`disabled_reason`](Session::disabled_reason) says it.
    pub fn disabled_reason_for(&self, id: &CommandId, given: &ParamValues) -> Option<Message> {
        let command = self.registry.command(id)?;
        if (command.enabled)(self, given) {
            return None;
        }
        Some(match &command.disabled_reason {
            Some(key) => Message::new(key.clone()),
            None => plain("This cannot be done now.".to_owned()),
        })
    }

    /// What a menu or palette shows for every command, in registration order.
    ///
    /// The shortcut is the command's default one while the keymap still binds it to the
    /// command, else the smallest chord bound to the command, else none.
    pub fn command_statuses(&self) -> Vec<CommandStatus> {
        let status = |command: &CommandDef| {
            let action = Action::Command(command.id.clone());
            let default = command
                .default_shortcut
                .map(|chord| chord.normalized(self.keymap.platform()))
                .filter(|chord| {
                    let limit = self.keymap.limit_of(&action);
                    let (panel, workspace) = match limit {
                        Some(KeyLimit::Panel(panel)) => (Some(panel), None),
                        Some(KeyLimit::Workspace(key)) => (None, Some(key.as_str())),
                        None => (None, None),
                    };
                    self.keymap.lookup(chord, panel, workspace) == Some(&action)
                });
            CommandStatus {
                id: command.id.clone(),
                label: command.label.clone(),
                shortcut: default.or_else(|| self.keymap.chords_for(&action).first().copied()),
                enabled: (command.enabled)(self, &ParamValues::new()),
            }
        };
        self.registry.commands().map(status).collect()
    }

    /// The key bindings.
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// The key bindings, for changes.
    pub fn keymap_mut(&mut self) -> &mut Keymap {
        &mut self.keymap
    }

    /// The default shortcuts that lost their chord to an earlier registration when the session
    /// was made.
    pub fn keymap_conflicts(&self) -> &[KeymapConflict] {
        &self.keymap_conflicts
    }

    /// Shows `step` on `model`, or nothing in particular.
    fn put_shown(&mut self, model: ObjectId, step: Option<ObjectId>) {
        match step {
            Some(step) => self.view.shown.insert(model, step),
            None => self.view.shown.remove(&model),
        };
    }

    /// Applies what a successful run asked to change.
    fn take_changes(&mut self, changes: SessionChanges) {
        self.said = changes.said;
        if changes.selection.is_some() || changes.selected_step.is_some() {
            self.pasted = changes.pasted;
        }
        if let Some(selection) = changes.selection {
            self.choose_in_stead(&selection);
            self.selection = selection;
            self.selected_step = None;
        }
        if let Some(step) = changes.selected_step {
            self.selected_step = step;
        }
        if let Some(view) = changes.view {
            self.view = view;
        }
        for (model, step) in changes.shown {
            self.put_shown(model, step);
        }
    }

    /// Forgets the chosen issue when `selection` chooses a model in its stead.
    fn choose_in_stead(&mut self, selection: &Selection) {
        if !selection.ids().is_empty() {
            self.issue = None;
        }
    }

    /// Drops the ids of objects that no longer exist from everything that names objects.
    fn prune(&mut self) {
        let document = self.editor.document();
        let exists = |id: ObjectId| document.object(id).is_some();
        self.selection.retain(exists);
        self.selected_step = self.selected_step.filter(|&step| exists(step));
        self.view
            .shown
            .retain(|&model, &mut step| exists(model) && exists(step));
        self.view.templates.retain(|&step| exists(step));
        self.view.open_folds.retain(|&fold| exists(fold));
        if self.supports.model.is_some_and(|model| !exists(model)) {
            self.supports = SupportSelection::default();
        }
    }
}

/// Runs `run` in `context`, then updates the context's session.
fn apply<'a>(
    mut context: CommandContext<'a>,
    run: impl FnOnce(&mut CommandContext<'a>) -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    let result = run(&mut context);
    let (session, changes) = context.into_parts();
    if result.is_ok() {
        session.take_changes(changes);
    }
    session.take_chosen(result.is_ok());
    session.prune();
    result
}
