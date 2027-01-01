// SPDX-License-Identifier: GPL-3.0-only
//! The control layer: the one set of requests that mods, scripts and remote programs use to drive
//! the application, the answers they get, and the channel that carries both across threads.
//!
//! A caller holds a `ControlHandle` and sends a `ControlRequest` with a function to run on the
//! answer. The interface thread owns the `ControlQueue`: it takes the pending calls once per frame,
//! runs each against the session and the interface, and calls the reply function. Lengths are
//! millimetres, angles radians and window positions egui points from the content's top left.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use glam::DVec3;
use vulcan_geom::Spot;
use vulcan_graph::history_list::HistoryRow;
use vulcan_graph::step::PlaceFound;
use vulcan_graph::{
    Document, KindId, Message, Object, ObjectId, ParamDef, ParamSchema, ParamValues,
};
use vulcan_profile::Profile;

use crate::Balance;
use crate::issues::IssueList;
use crate::slice::{Measured, SliceInfo};
use crate::supports::read::SupportsInfo;
use crate::{
    CommandId, IssueView, JobInfo, KeyChord, LayerView, ListRow, Modifiers, PanelId, PeelValue,
    Problem, Registry,
};

pub mod json;
pub mod server;

#[cfg(test)]
mod tests;

/// What a call gets back: the answer, or why there is none.
pub type ControlReply = Result<ControlAnswer, ControlError>;

/// One call a caller makes on the application.
#[derive(Debug, Clone, PartialEq)]
pub enum ControlRequest {
    /// Lists every command with its parameters and whether it can run now.
    ListCommands,
    /// Lists the kinds of steps with their settings.
    ListStepKinds,
    /// Runs a command with the given parameters.
    RunCommand {
        /// The command to run.
        command: CommandId,
        /// The parameters; the schema's defaults fill the rest.
        params: ParamValues,
    },
    /// Lists the tool modes with whether each is on.
    ListTools,
    /// Turns a tool mode on or off. A request to turn off a tool mode that stays on is refused.
    SetTool {
        /// The tool mode's id.
        tool: String,
        /// Whether the tool mode is to be on.
        on: bool,
        /// The options the tool mode starts with.
        options: ParamValues,
    },
    /// Reads the project and its objects.
    ReadProject {
        /// Which objects to include.
        objects: ObjectFilter,
    },
    /// Replaces the selection.
    Select {
        /// The objects to select.
        objects: Vec<ObjectId>,
    },
    /// Lists the named controls the interface shows now.
    ListControls,
    /// Simulates mouse input.
    Mouse {
        /// What the mouse does.
        action: MouseAction,
        /// The modifier keys held during it.
        modifiers: Modifiers,
    },
    /// Simulates keyboard input.
    Keys(KeysAction),
    /// Asks where a point of the world or a graph node shows in the window.
    FindPoint(FindPlace),
    /// Takes a picture of the window, or of one panel.
    Picture {
        /// The panel to picture; `None` pictures the whole window.
        panel: Option<PanelId>,
    },
    /// Waits for a state, up to a limit.
    Wait {
        /// The state to wait for.
        until: WaitUntil,
        /// The longest wait, in seconds.
        limit_s: f64,
    },
    /// Lists the running jobs and the last ended ones.
    ListJobs,
    /// Cancels a running job.
    CancelJob {
        /// The job's number, as in `JobInfo::id`.
        job: u64,
    },
    /// Reads the history list with every branch open.
    ReadHistory,
    /// Reads what is known about a result of a model.
    ReadResult {
        /// The model.
        model: ObjectId,
        /// The step whose result to read; `None` for the last step.
        step: Option<ObjectId>,
    },
    /// Reads the saved and built-in profiles of machines and resins.
    ReadProfiles,
    /// Reads the themes of the window, each with its colours.
    ReadThemes,
    /// Reads where the slice of a plate stands, with its numbers.
    ReadSlice {
        /// The plate; `None` for the first one.
        plate: Option<ObjectId>,
        /// Whether what each layer cures and how it differs from the one below are read too.
        figures: bool,
    },
    /// Draws one layer of a plate as a picture, sliced or not.
    ReadLayer {
        /// The plate; `None` for the first one.
        plate: Option<ObjectId>,
        /// The layer, counted from 0; one above the top gives the top one.
        layer: u32,
        /// The dots along the longer side of the picture.
        longest_side: u32,
        /// The one exposure of the layer to draw, 0 for the first; `None` for all together.
        exposure: Option<u32>,
    },
    /// Measures on a layer of a plate. Places are millimetres on the plate as it is seen from
    /// above, from its front left corner.
    MeasureLayer {
        /// The plate; `None` for the first one.
        plate: Option<ObjectId>,
        /// The layer, counted from 0; one above the top gives the top one.
        layer: u32,
        /// The place whose wall is measured, or where the distance starts.
        from: [f64; 2],
        /// Where the distance ends; `None` measures the wall at `from`.
        to: Option<[f64; 2]>,
    },
    /// Takes one of the pictures of the plate that the print file of the last slice carries.
    ReadPrintPicture {
        /// The plate; `None` for the first one.
        plate: Option<ObjectId>,
        /// Which picture, counted from 0.
        picture: u32,
    },
    /// Takes the picture of all layers of the last slice of a plate.
    ReadAllLayers {
        /// The plate; `None` for the first one.
        plate: Option<ObjectId>,
    },
    /// Reads the issues of a plate: all that can spoil its print, with what mends each.
    ReadIssues {
        /// The plate; `None` for the first one.
        plate: Option<ObjectId>,
    },
    /// Finds the spot that a ray meets first on a model.
    FindSpot {
        /// The model.
        model: ObjectId,
        /// Where the ray starts, world millimetres.
        from: DVec3,
        /// Which way it goes.
        direction: DVec3,
    },
    /// Reads the supports of a model.
    ReadSupports {
        /// The model.
        model: ObjectId,
        /// The step whose result to read; `None` for the last step.
        step: Option<ObjectId>,
        /// Whether to list every tip.
        with_tips: bool,
    },
}

impl ControlRequest {
    /// Whether answering the request takes a window.
    pub fn needs_window(&self) -> bool {
        matches!(
            self,
            ControlRequest::ListControls
                | ControlRequest::Mouse { .. }
                | ControlRequest::Keys(_)
                | ControlRequest::FindPoint(_)
                | ControlRequest::Picture { .. }
                | ControlRequest::ListTools
                | ControlRequest::SetTool { .. }
                | ControlRequest::ReadThemes
                | ControlRequest::Wait {
                    until: WaitUntil::InputDrawn,
                    ..
                }
        )
    }
}

/// Which objects `ControlRequest::ReadProject` returns.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectFilter {
    /// Every object.
    All,
    /// The objects of one kind.
    Kind(KindId),
    /// The objects with these ids.
    Ids(Vec<ObjectId>),
}

/// One mouse input.
#[derive(Debug, Clone, PartialEq)]
pub enum MouseAction {
    /// Moves the pointer.
    Move(Place),
    /// Presses a button.
    Press(Place, MouseButton),
    /// Releases a button.
    Release(Place, MouseButton),
    /// Presses and releases a button.
    Click(Place, MouseButton),
    /// Clicks twice in quick succession.
    DoubleClick(Place, MouseButton),
    /// Presses at the first point, moves through the rest and releases at the last.
    Drag {
        /// The window positions to move through, in egui points; at least two.
        points: Vec<[f64; 2]>,
        /// The button held during the drag.
        button: MouseButton,
    },
    /// Turns the wheel.
    Wheel {
        /// Where the pointer is.
        at: Place,
        /// The scroll amount, horizontal then vertical, in egui points.
        by: [f64; 2],
    },
}

/// Where a mouse input happens.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// A window position in egui points from the content's top left.
    At([f64; 2]),
    /// The centre of the named control.
    Control(String),
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    /// The main button.
    Primary,
    /// The middle button.
    Middle,
    /// The secondary button.
    Secondary,
}

/// One keyboard input.
#[derive(Debug, Clone, PartialEq)]
pub enum KeysAction {
    /// Presses and releases a chord.
    Press(KeyChord),
    /// Holds a chord down.
    Down(KeyChord),
    /// Releases a chord.
    Up(KeyChord),
    /// Types text.
    Type(String),
}

/// A point whose place in the window `ControlRequest::FindPoint` finds.
#[derive(Debug, Clone, PartialEq)]
pub enum FindPlace {
    /// A point of the 3D world, in millimetres.
    World([f64; 3]),
    /// A node of the step graph.
    Node(ObjectId),
}

/// A state `ControlRequest::Wait` waits for.
#[derive(Debug, Clone, PartialEq)]
pub enum WaitUntil {
    /// Every input sent so far has been handled and drawn.
    InputDrawn,
    /// Every step's result is up to date or has failed.
    StepsReady,
    /// The job with this number has ended.
    JobDone(u64),
    /// This many seconds have passed.
    Seconds(f64),
}

/// What a call returns on success.
#[derive(Debug, Clone, PartialEq)]
pub enum ControlAnswer {
    /// The call did what it was asked and has nothing to report.
    Done,
    /// The answer to `ControlRequest::ListCommands`.
    Commands(Vec<CommandInfo>),
    /// The answer to `ControlRequest::ListStepKinds`.
    StepKinds(Vec<StepKindInfo>),
    /// The answer to `ControlRequest::RunCommand`.
    Ran(CommandRan),
    /// The answer to `ControlRequest::ListTools`.
    Tools(Vec<ToolInfo>),
    /// The answer to `ControlRequest::ReadProject`.
    Project(ProjectState),
    /// The answer to `ControlRequest::ListControls`.
    Controls(Vec<ControlInfo>),
    /// The answer to `ControlRequest::FindPoint`.
    Found(FoundPlace),
    /// The answer to `ControlRequest::Picture`.
    Picture(Picture),
    /// The answer to `ControlRequest::Wait`.
    Waited {
        /// Whether the state was reached before the limit.
        reached: bool,
    },
    /// The answer to `ControlRequest::ListJobs`.
    Jobs(Vec<JobInfo>, Texts),
    /// The answer to `ControlRequest::ReadHistory`.
    History(Vec<HistoryRow>, Texts),
    /// The answer to `ControlRequest::ReadResult`.
    Result(ResultInfo),
    /// The answer to `ControlRequest::ReadProfiles`.
    Profiles {
        /// The machines, the built-in one first.
        machines: Vec<Profile>,
        /// The resins.
        resins: Vec<Profile>,
    },
    /// The answer to `ControlRequest::ReadThemes`.
    Themes(ThemesInfo),
    /// The answer to `ControlRequest::ReadSlice`.
    Slice(Box<SliceInfo>, Texts, LayerView, PeelValue),
    /// The answer to `ControlRequest::ReadIssues`, with the balance of the plate where its
    /// models have been weighed and reach it, and the rows of the list as it is shown.
    Issues(
        Arc<IssueList>,
        Texts,
        IssueView,
        Option<Arc<Balance>>,
        Vec<ListRow>,
    ),
    /// The answer to `ControlRequest::MeasureLayer`.
    Measured(Measured),
    /// The answer to `ControlRequest::FindSpot`; none where the ray meets no model.
    Spot(Option<Spot>),
    /// The answer to `ControlRequest::ReadSupports`.
    Supports(SupportsInfo),
}

/// The themes of the window as `ControlRequest::ReadThemes` shows them.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemesInfo {
    /// The chosen theme: "System", a stock theme or an own one.
    pub chosen: String,
    /// The stock themes, then the own ones.
    pub themes: Vec<ThemeInfo>,
}

/// One theme.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeInfo {
    /// The theme's name.
    pub name: String,
    /// Whether the program ships it, so that it cannot be changed.
    pub stock: bool,
    /// The stock theme it starts from: "dark" or "light".
    pub base: String,
    /// The colour of every role, as `#rrggbb`, by the role's id.
    pub colours: BTreeMap<String, String>,
    /// The ids of the roles whose colour differs from the base.
    pub changed: Vec<String>,
}

/// What is known about the result of a model at one step.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultInfo {
    /// The size of the box around the result, in millimetres, when there is a shape.
    pub size_mm: Option<[f64; 3]>,
    /// The number of triangles.
    pub triangles: u64,
    /// One line about the result.
    pub facts: String,
    /// How long the result took to make, in milliseconds, when it was made.
    pub time_ms: Option<f64>,
    /// What the person should know about the result.
    pub warnings: Vec<Message>,
    /// Why there is no result.
    pub error: Option<Message>,
    /// Whether the result matches the present settings.
    pub up_to_date: bool,
    /// How the places the step's settings name on the surface fared.
    pub places: Vec<PlaceFound>,
    /// The sentences of the warnings and the error.
    pub texts: Texts,
}

/// The English sentence of each message an answer carries, for a reader that knows no keys.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Texts(Vec<(Message, String)>);

impl Texts {
    /// The sentences of `messages`, as `registry` words them.
    pub fn of<'a>(registry: &Registry, messages: impl IntoIterator<Item = &'a Message>) -> Texts {
        let worded = |message: &Message| (message.clone(), registry.text(message));
        Texts(messages.into_iter().map(worded).collect())
    }

    /// The sentence of `message`, when the answer carries it.
    pub fn get(&self, message: &Message) -> Option<&str> {
        let found = self.0.iter().find(|(worded, _)| worded == message);
        found.map(|(_, text)| text.as_str())
    }
}

/// A command as `ControlRequest::ListCommands` shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandInfo {
    /// The command's id.
    pub id: String,
    /// The command's English label.
    pub label: String,
    /// The parameters a run takes.
    pub params: ParamSchema,
    /// The shortcut, as chord text, when the command has one now.
    pub shortcut: Option<String>,
    /// Whether the command can run now.
    pub can_run: bool,
    /// The text a person would see saying why the command cannot run.
    pub reason: Option<String>,
    /// Whether a run goes on as a job after the answer.
    pub job: bool,
}

/// A kind of step as `ControlRequest::ListStepKinds` shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct StepKindInfo {
    /// The kind's id.
    pub id: String,
    /// The kind's English label.
    pub label: String,
    /// Whether `step.add` adds a step of this kind.
    pub can_add: bool,
    /// The settings of this kind's own.
    pub settings: Vec<ParamDef>,
}

/// What a command run did.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandRan {
    /// The label of the undo step the run recorded, when it recorded one.
    pub undo: Option<String>,
    /// The objects the run added, changed and removed.
    pub changes: ObjectChanges,
    /// The status line text after the run.
    pub status: String,
    /// The number of the job the run started, when the command is a job.
    pub job: Option<u64>,
}

/// The objects an edit added, changed and removed, each list ascending by id.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ObjectChanges {
    /// Objects the edit added.
    pub added: Vec<ObjectId>,
    /// Objects present before and after whose values differ.
    pub changed: Vec<ObjectId>,
    /// Objects the edit removed.
    pub removed: Vec<ObjectId>,
}

/// A tool mode as `ControlRequest::ListTools` shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolInfo {
    /// The tool mode's id.
    pub id: String,
    /// The tool mode's English label.
    pub label: String,
    /// The options the tool mode takes.
    pub options: ParamSchema,
    /// Whether the tool mode is on.
    pub on: bool,
}

/// What `ControlRequest::ReadProject` returns.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectState {
    /// The project.
    pub project: ProjectInfo,
    /// The project's objects that the filter kept.
    pub objects: Vec<Object>,
    /// The selected objects, primary last.
    pub selection: Vec<ObjectId>,
    /// The status line text.
    pub status: String,
    /// The step each model is shown at, for the models not shown at their last step.
    pub shown: BTreeMap<ObjectId, ObjectId>,
    /// The models that shape another one and are not printed.
    pub tools: BTreeSet<ObjectId>,
    /// The steps whose results are drawn faintly beside the shown ones.
    pub templates: BTreeSet<ObjectId>,
    /// The model each attached model is attached to.
    pub attached: BTreeMap<ObjectId, ObjectId>,
    /// The runs that ended in a crash and left a project to recover.
    pub crashed: Vec<CrashedProject>,
    /// What is wrong with the project.
    pub problems: Vec<Problem>,
    /// The sentences of the problems.
    pub texts: Texts,
}

/// The open project.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectInfo {
    /// The project's display name.
    pub name: String,
    /// The file the project is saved to, when it has one.
    pub path: Option<PathBuf>,
    /// Whether the project has unsaved changes.
    pub modified: bool,
}

/// A project a crashed run left behind.
#[derive(Debug, Clone, PartialEq)]
pub struct CrashedProject {
    /// The name of the run's folder.
    pub id: String,
    /// The name of the project.
    pub project: String,
    /// When the run last recorded its project, in milliseconds of Unix time.
    pub time_ms: u64,
}

/// A named control of the interface.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlInfo {
    /// The control's name.
    pub name: String,
    /// The control's role, such as `button` or `menu_item`.
    pub kind: String,
    /// The control's rectangle as left, top, width and height, in egui points from the content's
    /// top left.
    pub rect: [f64; 4],
    /// Whether the control accepts input.
    pub enabled: bool,
    /// Whether the control is checked, for a control that can be.
    pub checked: Option<bool>,
}

/// Where a point shows in the window.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundPlace {
    /// The window position in egui points from the content's top left, when the point has one.
    pub at: Option<[f64; 2]>,
    /// Whether a person could see and click the point there.
    pub state: FoundState,
}

/// Whether a found point can be seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundState {
    /// The point shows in the window.
    Visible,
    /// The point's view is not shown.
    Hidden,
    /// Something else is drawn over the point.
    Covered,
    /// The point lies outside the view.
    Outside,
}

/// A picture of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// The width, in pixels.
    pub width: u32,
    /// The height, in pixels.
    pub height: u32,
    /// The picture as PNG bytes.
    pub png: Vec<u8>,
}

/// Why a call has no answer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ControlError {
    /// No function has this name.
    #[error("unknown function: {0}")]
    UnknownFunction(String),
    /// The arguments do not fit the function.
    #[error("bad request: {0}")]
    BadRequest(String),
    /// The application refused; the text is what a person would see.
    #[error("{0}")]
    Refused(String),
}

/// The objects added, changed and removed between two states of a document.
pub fn object_changes(before: &Document, after: &Document) -> ObjectChanges {
    let before: BTreeMap<ObjectId, &Object> = before
        .objects()
        .map(|object| (object.id(), object))
        .collect();
    let after: BTreeMap<ObjectId, &Object> = after
        .objects()
        .map(|object| (object.id(), object))
        .collect();
    let ids: BTreeSet<ObjectId> = before.keys().chain(after.keys()).copied().collect();
    let mut changes = ObjectChanges::default();
    for id in ids {
        match (before.get(&id), after.get(&id)) {
            (None, Some(_)) => changes.added.push(id),
            (Some(_), None) => changes.removed.push(id),
            (Some(old), Some(new)) if old != new => changes.changed.push(id),
            _ => {}
        }
    }
    changes
}

/// A call waiting for the interface thread.
pub struct PendingCall {
    /// What the caller asked for.
    pub request: ControlRequest,
    /// Receives the reply; runs on the interface thread.
    pub on_reply: Box<dyn FnOnce(ControlReply) + Send>,
}

impl fmt::Debug for PendingCall {
    /// Prints the request; the reply function has no text form.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingCall")
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

/// The function a send calls to wake the interface thread.
type Waker = Arc<dyn Fn() + Send + Sync>;

/// What the handle and the queue share.
struct Shared {
    /// Calls not yet taken, oldest first.
    pending: Mutex<Vec<PendingCall>>,
    /// Wakes the interface thread; set once by the queue's owner.
    waker: Mutex<Option<Waker>>,
    /// Set by `ControlHandle::release_held`, cleared when the queue reports it.
    release_held: AtomicBool,
}

impl Shared {
    /// Locks `mutex`; a holder that panicked leaves plain data behind, so the lock is still used.
    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Calls the waker, outside every lock.
    fn wake(&self) {
        let waker = Shared::lock(&self.waker).clone();
        if let Some(wake) = waker {
            wake();
        }
    }
}

/// A new handle and the queue it feeds.
pub fn control_channel() -> (ControlHandle, ControlQueue) {
    let shared = Arc::new(Shared {
        pending: Mutex::new(Vec::new()),
        waker: Mutex::new(None),
        release_held: AtomicBool::new(false),
    });
    (
        ControlHandle {
            shared: Arc::clone(&shared),
        },
        ControlQueue { shared },
    )
}

/// The sending side of the channel. Clones feed the same queue and may live on any thread.
#[derive(Clone)]
pub struct ControlHandle {
    /// The state shared with the queue.
    shared: Arc<Shared>,
}

impl ControlHandle {
    /// Queues `request` and wakes the interface thread. It never waits for the interface.
    /// `on_reply` runs on the interface thread once the request has been handled.
    pub fn send(
        &self,
        request: ControlRequest,
        on_reply: impl FnOnce(ControlReply) + Send + 'static,
    ) {
        Shared::lock(&self.shared.pending).push(PendingCall {
            request,
            on_reply: Box::new(on_reply),
        });
        self.shared.wake();
    }

    /// Asks the program to release every simulated button and key still held, for a caller that
    /// ended while holding some. It never waits for the interface.
    pub fn release_held(&self) {
        self.shared.release_held.store(true, Ordering::SeqCst);
        self.shared.wake();
    }
}

/// The receiving side of the channel, owned by the interface thread.
pub struct ControlQueue {
    /// The state shared with the handles.
    shared: Arc<Shared>,
}

impl ControlQueue {
    /// Removes and returns every pending call, oldest first.
    pub fn take(&mut self) -> Vec<PendingCall> {
        std::mem::take(&mut *Shared::lock(&self.shared.pending))
    }

    /// Whether a handle asked to release the held buttons and keys since the last call. The
    /// request is reported once.
    pub fn take_release_held(&mut self) -> bool {
        self.shared.release_held.swap(false, Ordering::SeqCst)
    }

    /// Sets the function every send and release request calls, from the sending thread. It wakes
    /// the interface thread so it draws a frame and takes the call.
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        *Shared::lock(&self.shared.waker) = Some(Arc::new(wake));
    }
}
