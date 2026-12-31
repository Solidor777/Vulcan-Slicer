// SPDX-License-Identifier: GPL-3.0-only
//! Simulated mouse and keyboard input.
//!
//! A change request becomes a list of steps, each the events of one frame. The driver submits one
//! step per frame through the inspection plugin, which adds the events to the next frame's input
//! and says when that frame has been drawn. A gate plugin, registered before the inspection
//! plugin, drops the real pointer's events while a mouse call runs and while a simulated button is
//! held.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, PointerButton, Pos2};
use egui_inspection::{InspectionPlugin, Request, Response};
use vulcan_cmd::control::{
    ControlAnswer, ControlError, ControlQueue, ControlReply, ControlRequest, KeysAction,
    MouseAction, MouseButton, PendingCall, Place, WaitUntil,
};
use vulcan_cmd::{Key, KeyChord, Platform};

use super::controls::{self, Control, Refusal};
use crate::control::ControlText;
use crate::shortcuts::key_of;
use crate::strings::Strings;

/// The distance, in points, the pointer may move between a press and a release for the pair to
/// be a click.
const CLICK_SLOP_POINTS: f32 = 4.0;

/// The longest time between two clicks that make a double click, in seconds.
const DOUBLE_CLICK_SECONDS: f64 = 0.5;

/// Seconds without any call after which a held button or key is released.
const HOLD_LIMIT_S: f64 = 30.0;

/// Every pointer button the toolkit tells apart.
const REAL_BUTTONS: [PointerButton; 5] = [
    PointerButton::Primary,
    PointerButton::Secondary,
    PointerButton::Middle,
    PointerButton::Extra1,
    PointerButton::Extra2,
];

/// The function that receives the reply of a call.
pub(crate) type Reply = Box<dyn FnOnce(ControlReply) + Send>;

/// The accessibility tree an inspection request returned; `None` inside when there is none yet.
type TreeSlot = Arc<Mutex<Option<Option<egui::accesskit::TreeUpdate>>>>;

/// Locks `mutex`; a holder that panicked leaves plain data behind, so the lock is still used.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the simulated devices hold now. The gate and the driver share it.
#[derive(Default)]
struct Hold {
    /// The buttons held down.
    buttons: Vec<PointerButton>,
    /// The keys held down, each with the modifiers it was pressed with.
    keys: Vec<(egui::Key, Modifiers)>,
    /// Where the simulated pointer is, in egui points.
    pos: Option<Pos2>,
    /// Whether a real Escape press was taken from the input since the driver last looked.
    escaped: bool,
    /// Whether a mouse call is running, from the frame it starts to the frame it is answered.
    /// The real pointer is ignored for as long as it is.
    call_active: bool,
    /// The real buttons the toolkit holds down, as they were when the last mouse call started.
    real_down: Vec<PointerButton>,
    /// Where the held primary button went down, in egui points.
    press_at: Option<Pos2>,
    /// Whether the held primary button has moved beyond the click slop since it went down, which
    /// makes the press a drag.
    dragging: bool,
}

impl Hold {
    /// The modifiers of every held key together.
    fn modifiers(&self) -> Modifiers {
        self.keys
            .iter()
            .fold(Modifiers::NONE, |all, (_, modifiers)| all.plus(*modifiers))
    }

    /// Whether any button or key is held.
    fn any(&self) -> bool {
        !self.buttons.is_empty() || !self.keys.is_empty()
    }

    /// Updates the held state with what `events` press, release and move.
    fn observe(&mut self, events: &[Event]) {
        for event in events {
            match event {
                Event::PointerMoved(pos) => {
                    self.pos = Some(*pos);
                    let slop = CLICK_SLOP_POINTS;
                    if self.press_at.is_some_and(|at| (*pos - at).length() >= slop) {
                        self.dragging = true;
                    }
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    self.pos = Some(*pos);
                    self.real_down.retain(|held| held != button);
                    self.buttons.retain(|held| held != button);
                    if *button == PointerButton::Primary {
                        self.press_at = pressed.then_some(*pos);
                        self.dragging = false;
                    }
                    if *pressed {
                        self.buttons.push(*button);
                    }
                }
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    repeat: false,
                    ..
                } => {
                    self.keys.retain(|(held, _)| held != key);
                    if *pressed {
                        self.keys.push((*key, *modifiers));
                    }
                }
                _ => {}
            }
        }
    }

    /// The events that release everything held, and the state after them. A primary button that
    /// is dragging is released after an Escape press, which makes the pane that reads the drag
    /// cancel it as it does for a person; a press that is no drag is only released.
    fn release_all(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let pos = self.pos.unwrap_or(Pos2::ZERO);
        if self.dragging && self.buttons.contains(&PointerButton::Primary) {
            for pressed in [true, false] {
                events.push(Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        self.press_at = None;
        self.dragging = false;
        for button in self.buttons.drain(..) {
            events.push(Event::PointerButton {
                pos,
                button,
                pressed: false,
                modifiers: Modifiers::NONE,
            });
        }
        for (key, modifiers) in self.keys.drain(..) {
            events.push(Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers,
            });
        }
        if !events.is_empty() {
            events.push(Event::ModifiersChanged(Modifiers::NONE));
        }
        events
    }
}

/// The plugin that drops the real pointer's events while a simulated button is held or a mouse
/// call is running, and takes a real Escape press while a button is held, which releases it.
/// The real release of a button the person pressed before the gate closed is let through at the
/// simulated pointer's position, so the toolkit does not keep that button down.
struct Gate {
    /// What the simulated devices hold.
    hold: Arc<Mutex<Hold>>,
}

impl egui::Plugin for Gate {
    /// The plugin's name in egui's debug output.
    fn debug_name(&self) -> &'static str {
        "vulcan_input_gate"
    }

    /// Removes the real pointer events of this frame's input while a simulated button is held
    /// or a mouse call is running, and the Escape presses while a button is held. Events the
    /// inspection plugin adds come later in the hook order.
    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let mut hold = lock(&self.hold);
        let held = !hold.buttons.is_empty();
        if !held && !hold.call_active {
            return;
        }
        let pos = hold.pos;
        let events = std::mem::take(&mut input.events);
        input.events = events
            .into_iter()
            .filter_map(|event| match event {
                Event::PointerButton {
                    button,
                    pressed: false,
                    modifiers,
                    pos: real,
                } if hold.real_down.contains(&button) && !hold.buttons.contains(&button) => {
                    hold.real_down.retain(|down| *down != button);
                    Some(Event::PointerButton {
                        pos: pos.unwrap_or(real),
                        button,
                        pressed: false,
                        modifiers,
                    })
                }
                Event::PointerMoved(_)
                | Event::PointerButton { .. }
                | Event::PointerGone
                | Event::MouseWheel { .. } => None,
                Event::Key {
                    key: egui::Key::Escape,
                    pressed,
                    ..
                } if held => {
                    hold.escaped |= pressed;
                    None
                }
                other => Some(other),
            })
            .collect();
    }
}

/// The events of one frame of a simulated input.
struct Step {
    /// The events, in order.
    events: Vec<Event>,
    /// Whether the frame asks the toolkit for the system clipboard, which it answers with a paste
    /// event on a later frame.
    paste: bool,
    /// Whether the frame only puts the modifiers back to the ones the held keys make.
    restore: bool,
}

impl Step {
    /// A step that sends `events`.
    fn of(events: Vec<Event>) -> Step {
        Step {
            events,
            paste: false,
            restore: false,
        }
    }

    /// A step that only puts the modifiers back to the ones the held keys make.
    fn restore() -> Step {
        Step {
            events: Vec::new(),
            paste: false,
            restore: true,
        }
    }
}

/// How a change request is carried out.
enum Stage {
    /// The request names a control; its position comes from the accessibility tree.
    Tree(Option<TreeSlot>),
    /// The steps still to send, and whether the last one sent has been drawn.
    Steps {
        /// The steps not yet sent.
        steps: VecDeque<Step>,
        /// Set once the frame that applies the step last sent has been drawn.
        last: Option<Arc<AtomicBool>>,
    },
}

/// The change request that is being carried out.
struct Active {
    /// The request.
    request: ControlRequest,
    /// Receives the reply.
    reply: Reply,
    /// How far the request has come.
    stage: Stage,
    /// Whether a frame has passed since its last step in which no view was still at work on it.
    quiet: bool,
}

/// A request that runs beside the changes.
enum Other {
    /// A list of the named controls, waiting for the accessibility tree.
    List {
        /// Receives the reply.
        reply: Reply,
        /// How many changes had been sent when the request arrived; the list is asked for once
        /// they have all been answered.
        after: u64,
        /// The tree, once asked for.
        slot: Option<TreeSlot>,
    },
    /// A wait for the changes sent before it: it is reached once those changes were answered in an
    /// earlier frame, so the frame that shows the last change has been drawn.
    Drawn {
        /// Receives the reply.
        reply: Reply,
        /// How many changes had been sent when the wait arrived.
        target: u64,
        /// The pass in which those changes were first found answered.
        answered: Option<u64>,
        /// When the wait ends unreached.
        deadline: Instant,
    },
    /// A wait for a number of seconds.
    Seconds {
        /// Receives the reply.
        reply: Reply,
        /// How many changes had been sent when the request arrived; the seconds count from the
        /// moment they have all been answered.
        after: u64,
        /// The seconds to wait.
        seconds: f64,
        /// The most seconds the caller waits.
        limit_s: f64,
        /// When the wait ends, once it has started.
        until: Option<Instant>,
    },
}

/// A mouse or keys call that waits for its turn among the changes.
struct Waiting {
    /// How many changes had been sent before it: it starts once that many are answered.
    after: u64,
    /// The request.
    request: ControlRequest,
    /// Receives the reply.
    reply: Reply,
}

/// A request for the application, kept until the changes sent before it have been answered.
struct AppCall {
    /// How many changes had been sent when the call arrived. A change of the application counts
    /// as sent itself, so the call that follows it waits for its answer.
    after: u64,
    /// The request.
    request: ControlRequest,
    /// Receives the reply.
    reply: Reply,
}

/// Carries out the control requests that simulate input or read the controls.
pub(crate) struct Driver {
    /// The calls the interface thread has not taken yet.
    queue: ControlQueue,
    /// Whether the queue's waker is set.
    attached: bool,
    /// Whether the two plugins are registered.
    plugged: bool,
    /// What the simulated devices hold.
    hold: Arc<Mutex<Hold>>,
    /// The change being carried out.
    current: Option<Active>,
    /// The mouse and keys calls behind it, oldest first.
    waiting: VecDeque<Waiting>,
    /// The requests that run beside the changes.
    others: Vec<Other>,
    /// How many changes have been taken: mouse, keys, run command, set tool and select. One
    /// runs at a time, in the order sent, and answers after the frame that shows its result.
    sent: u64,
    /// How many changes have been answered. The replies of the changes the application carries
    /// out count into it too.
    answered: Arc<AtomicU64>,
    /// The input time at which the last call ended while something was held.
    idle_since: Option<f64>,
    /// The input time of the last simulated button release, in seconds.
    last_release: Option<f64>,
    /// The pass in which the last step was sent.
    stepped_in: Option<u64>,
    /// The requests for the application, oldest first.
    app_calls: VecDeque<AppCall>,
}

/// The egui modifiers that `modifiers` stand for on `platform`: `Mod` is Cmd on macOS and Ctrl
/// elsewhere, and egui's `command` flag is set for it on both.
fn egui_modifiers(modifiers: vulcan_cmd::Modifiers, platform: Platform) -> Modifiers {
    let mac = platform == Platform::MacOs;
    Modifiers {
        alt: modifiers.alt,
        shift: modifiers.shift,
        ctrl: modifiers.control || (modifiers.command && !mac),
        mac_cmd: modifiers.command && mac,
        command: modifiers.command || (modifiers.control && !mac),
    }
}

/// The toolkit key that is `key` in the keymap.
fn egui_key_of(key: Key) -> Option<egui::Key> {
    egui::Key::ALL
        .iter()
        .copied()
        .find(|candidate| key_of(*candidate) == Some(key))
}

/// The toolkit button for `button`.
fn egui_button(button: MouseButton) -> PointerButton {
    match button {
        MouseButton::Primary => PointerButton::Primary,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::Secondary => PointerButton::Secondary,
    }
}

/// A window position of a call, as the toolkit's point.
fn point_of(at: [f64; 2]) -> Pos2 {
    egui::pos2(at[0] as f32, at[1] as f32)
}

/// The steps of the mouse action `action`, with its position `at` where it has one.
fn mouse_steps(action: &MouseAction, at: Option<Pos2>) -> Result<VecDeque<Step>, ControlError> {
    let moved = |pos| Step::of(vec![Event::PointerMoved(pos)]);
    let button = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let at = || at.ok_or_else(|| ControlError::BadRequest("the call has no position".into()));
    let mut steps = VecDeque::new();
    match action {
        MouseAction::Move(_) => steps.push_back(moved(at()?)),
        MouseAction::Press(_, which) => {
            let (pos, which) = (at()?, egui_button(*which));
            steps.push_back(moved(pos));
            steps.push_back(Step::of(vec![button(pos, which, true)]));
        }
        MouseAction::Release(_, which) => {
            let (pos, which) = (at()?, egui_button(*which));
            steps.push_back(moved(pos));
            steps.push_back(Step::of(vec![button(pos, which, false)]));
        }
        MouseAction::Click(_, which) => {
            let (pos, which) = (at()?, egui_button(*which));
            steps.push_back(moved(pos));
            steps.push_back(Step::of(vec![button(pos, which, true)]));
            steps.push_back(Step::of(vec![button(pos, which, false)]));
        }
        MouseAction::DoubleClick(_, which) => {
            let (pos, which) = (at()?, egui_button(*which));
            steps.push_back(moved(pos));
            steps.push_back(Step::of(vec![
                button(pos, which, true),
                button(pos, which, false),
                button(pos, which, true),
                button(pos, which, false),
            ]));
        }
        MouseAction::Drag { points, button: b } => {
            let which = egui_button(*b);
            let [first, rest @ ..] = points.as_slice() else {
                return Err(ControlError::BadRequest(
                    "a drag needs at least two points".into(),
                ));
            };
            if rest.is_empty() {
                return Err(ControlError::BadRequest(
                    "a drag needs at least two points".into(),
                ));
            }
            let start = point_of(*first);
            steps.push_back(moved(start));
            steps.push_back(Step::of(vec![button(start, which, true)]));
            for point in rest {
                steps.push_back(moved(point_of(*point)));
            }
            let end = point_of(rest[rest.len() - 1]);
            steps.push_back(Step::of(vec![button(end, which, false)]));
        }
        MouseAction::Wheel { by, .. } => {
            steps.push_back(moved(at()?));
            steps.push_back(Step::of(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(by[0] as f32, by[1] as f32),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            }]));
        }
    }
    Ok(steps)
}

/// The key events of the chord `chord`: down, up or both.
fn key_events(chord: &KeyChord, down: bool, up: bool) -> Result<Vec<Event>, ControlError> {
    let key = egui_key_of(chord.key)
        .ok_or_else(|| ControlError::BadRequest("the toolkit has no such key".into()))?;
    let modifiers = egui_modifiers(chord.modifiers, Platform::current());
    let event = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    let mut events = Vec::new();
    if down {
        events.push(event(true));
    }
    if up {
        events.push(event(false));
    }
    Ok(events)
}

/// The steps of the keyboard action `action`.
///
/// The toolkit reports the main shortcut key with C and X as copy and cut events instead of key
/// events, and asks the system clipboard for the text of a paste with V; a chord of those keys
/// that is only that key on this platform, `Mod` or on Windows and Linux `Ctrl`, is sent the same
/// way.
fn key_steps(action: &KeysAction) -> Result<VecDeque<Step>, ControlError> {
    let mut steps = VecDeque::new();
    match action {
        KeysAction::Press(chord) => {
            let only_command = chord.normalized(Platform::current()).modifiers
                == vulcan_cmd::Modifiers {
                    command: true,
                    ..vulcan_cmd::Modifiers::default()
                };
            let step = match chord.key {
                Key::C if only_command => Step::of(vec![Event::Copy]),
                Key::X if only_command => Step::of(vec![Event::Cut]),
                Key::V if only_command => Step {
                    events: Vec::new(),
                    paste: true,
                    restore: false,
                },
                _ => Step::of(key_events(chord, true, true)?),
            };
            steps.push_back(step);
        }
        KeysAction::Down(chord) => steps.push_back(Step::of(key_events(chord, true, false)?)),
        KeysAction::Up(chord) => steps.push_back(Step::of(key_events(chord, false, true)?)),
        KeysAction::Type(text) => steps.push_back(Step::of(vec![Event::Text(text.clone())])),
    }
    Ok(steps)
}

/// Whether `request` changes the program or simulates input: the calls that wait their turn
/// among the changes.
fn is_change(request: &ControlRequest) -> bool {
    matches!(
        request,
        ControlRequest::Mouse { .. }
            | ControlRequest::Keys(_)
            | ControlRequest::RunCommand { .. }
            | ControlRequest::SetTool { .. }
            | ControlRequest::Select { .. }
    )
}

/// Whether `request` is a mouse call that presses a button.
fn presses_button(request: &ControlRequest) -> bool {
    matches!(
        request,
        ControlRequest::Mouse {
            action: MouseAction::Press(..)
                | MouseAction::Click(..)
                | MouseAction::DoubleClick(..)
                | MouseAction::Drag { .. },
            ..
        }
    )
}

/// The place a mouse action happens at, when it has one.
fn place_of(action: &MouseAction) -> Option<&Place> {
    match action {
        MouseAction::Move(place)
        | MouseAction::Press(place, _)
        | MouseAction::Release(place, _)
        | MouseAction::Click(place, _)
        | MouseAction::DoubleClick(place, _)
        | MouseAction::Wheel { at: place, .. } => Some(place),
        MouseAction::Drag { .. } => None,
    }
}

/// The name of the control a mouse request acts on, when it names one.
fn control_name(request: &ControlRequest) -> Option<&str> {
    let ControlRequest::Mouse { action, .. } = request else {
        return None;
    };
    match place_of(action) {
        Some(Place::Control(name)) => Some(name),
        _ => None,
    }
}

/// The steps of a change request, with `at` the position of the control it names.
fn plan(request: &ControlRequest, at: Option<Pos2>) -> Result<VecDeque<Step>, ControlError> {
    match request {
        ControlRequest::Mouse { action, modifiers } => {
            let at = match place_of(action) {
                Some(Place::At(point)) => Some(point_of(*point)),
                _ => at,
            };
            let mut steps = mouse_steps(action, at)?;
            if egui_modifiers(*modifiers, Platform::current()) != Modifiers::NONE {
                steps.push_back(Step::restore());
            }
            Ok(steps)
        }
        ControlRequest::Keys(action) => key_steps(action),
        _ => Ok(VecDeque::new()),
    }
}

/// Asks the inspection plugin to serve `request` and call `on_reply` with the answer.
fn submit(
    ctx: &egui::Context,
    request: Request,
    on_reply: impl FnOnce(Response) + Send + Sync + 'static,
) {
    ctx.with_plugin::<InspectionPlugin, _>(|plugin| plugin.submit(request, on_reply));
}

/// Asks for the accessibility tree and returns the slot its answer lands in.
fn ask_tree(ctx: &egui::Context) -> TreeSlot {
    let slot: TreeSlot = Arc::default();
    let put = Arc::clone(&slot);
    submit(ctx, Request::GetTree, move |response| {
        let tree = match response {
            Response::Tree { accesskit, .. } => accesskit,
            _ => None,
        };
        *lock(&put) = Some(tree);
    });
    slot
}

/// The refusal as the text a person reads.
fn refusal_text(strings: &Strings, refusal: &Refusal, name: &str) -> String {
    match refusal {
        Refusal::None => strings.format(ControlText::None, &[("name", name)]),
        Refusal::Several(count) => {
            let count = count.to_string();
            strings.format(ControlText::Several, &[("name", name), ("count", &count)])
        }
        Refusal::Disabled => strings.format(ControlText::Disabled, &[("name", name)]),
        Refusal::Outside => strings.format(ControlText::Outside, &[("name", name)]),
        Refusal::Covered => strings.format(ControlText::Covered, &[("name", name)]),
    }
}

/// Where the mark of [`input_unanswered`] is kept.
fn unanswered_mark() -> egui::Id {
    egui::Id::unique("input unanswered")
}

/// Says in this frame that what a click or a stroke has met is still being worked out. The call
/// that sent the input is answered after a frame in which nothing says so.
pub(crate) fn input_unanswered(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(unanswered_mark(), true));
}

/// Whether [`input_unanswered`] was called since this was last asked.
pub(crate) fn take_unanswered(ctx: &egui::Context) -> bool {
    let mark = ctx.data_mut(|data| data.remove_temp::<bool>(unanswered_mark()));
    mark.is_some()
}

impl Driver {
    /// A driver that serves the calls of `queue`.
    pub(crate) fn new(queue: ControlQueue) -> Driver {
        Driver {
            queue,
            attached: false,
            plugged: false,
            hold: Arc::default(),
            current: None,
            waiting: VecDeque::new(),
            others: Vec::new(),
            sent: 0,
            answered: Arc::default(),
            last_release: None,
            stepped_in: None,
            idle_since: None,
            app_calls: VecDeque::new(),
        }
    }

    /// Makes a send from any thread run the window's logic, also while it is hidden.
    pub(crate) fn attach(&mut self, ctx: &egui::Context) {
        if self.attached {
            return;
        }
        self.attached = true;
        let ctx = ctx.clone();
        self.queue.set_waker(move || ctx.request_repaint());
    }

    /// Whether a call or a held button or key needs frames to keep coming.
    pub(crate) fn busy(&self) -> bool {
        self.current.is_some()
            || !self.waiting.is_empty()
            || !self.others.is_empty()
            || !self.app_calls.is_empty()
            || lock(&self.hold).any()
    }

    /// Whether a call can only go on in a drawn frame: mouse and keys, the list of controls and
    /// a wait for drawn input.
    pub(crate) fn needs_drawing(&self) -> bool {
        self.current.is_some()
            || !self.waiting.is_empty()
            || self
                .others
                .iter()
                .any(|other| !matches!(other, Other::Seconds { .. }))
    }

    /// Whether a simulated button or key is held down.
    pub(crate) fn holds(&self) -> bool {
        lock(&self.hold).any()
    }

    /// Registers the gate and the inspection plugin, once, the gate first.
    fn plug_in(&mut self, ctx: &egui::Context) {
        if self.plugged {
            return;
        }
        self.plugged = true;
        ctx.add_plugin(Gate {
            hold: Arc::clone(&self.hold),
        });
        ctx.add_plugin(InspectionPlugin::new(None));
    }

    /// Takes the pending calls, advances the calls that are running and releases what a caller
    /// left held. A release a caller asked for also refuses the presses that still wait for the
    /// double-click gap. Runs once per frame, after the toolkit has read the frame's input: a step
    /// sent here applies at the start of the next frame. It also runs without a frame while the
    /// window is hidden.
    pub(crate) fn serve(&mut self, ctx: &egui::Context, strings: &Strings, service_busy: bool) {
        self.attach(ctx);
        let now = ctx.input(|input| input.time);
        let released = self.queue.take_release_held();
        let escaped = std::mem::take(&mut lock(&self.hold).escaped);
        if released || escaped {
            self.release_all(ctx);
            if matches!(
                self.current.as_ref().map(|active| &active.request),
                Some(ControlRequest::Mouse { .. })
            ) {
                let text = strings.text(ControlText::Escaped).to_owned();
                if let Some(active) = self.current.take() {
                    self.finish(active.reply, Err(ControlError::Refused(text)));
                }
            }
        }
        if released {
            self.refuse_waiting_presses(ctx, strings, now);
        }
        for call in self.queue.take() {
            self.enqueue(ctx, call);
        }
        if self.current.is_none() {
            self.start_next(ctx);
        }
        let unanswered = take_unanswered(ctx);
        self.advance(ctx, strings, unanswered);
        if self.current.is_none() && !self.waiting.is_empty() {
            self.start_next(ctx);
            self.advance(ctx, strings, unanswered);
        }
        self.advance_others(ctx);
        self.keep_or_release_holds(ctx, now, service_busy);
        if self.current.is_some() {
            ctx.request_repaint();
        }
    }

    /// Refuses the calls at the front of the queue that wait for the double-click gap before a
    /// press, so a release asked for by a caller that went away does not leave them to run in full
    /// afterwards. The first call that is not ready, or that does not press a button, and every
    /// call behind it stay in the queue; a call that has not been enqueued yet is not refused.
    fn refuse_waiting_presses(&mut self, ctx: &egui::Context, strings: &Strings, now: f64) {
        loop {
            let answered = self.answered.load(Ordering::SeqCst);
            let waits = self.waiting.front().is_some_and(|next| {
                next.after <= answered
                    && presses_button(&next.request)
                    && self.presses_too_soon(ctx, now)
            });
            // A call taken off the queue unanswered leaves `answered` behind `sent` for good, and
            // every later call waits for that count; so the check comes before the removal.
            if !waits {
                return;
            }
            let Some(Waiting { reply, .. }) = self.waiting.pop_front() else {
                return;
            };
            let text = strings.text(ControlText::Ended).to_owned();
            self.finish(reply, Err(ControlError::Refused(text)));
        }
    }

    /// Sorts a new call into the changes, the requests beside them, or an immediate answer.
    fn enqueue(&mut self, ctx: &egui::Context, call: PendingCall) {
        let PendingCall { request, on_reply } = call;
        self.plug_in(ctx);
        match request {
            ControlRequest::Mouse { .. } | ControlRequest::Keys(_) => {
                let after = self.sent;
                self.sent += 1;
                self.waiting.push_back(Waiting {
                    after,
                    request,
                    reply: on_reply,
                });
            }
            ControlRequest::RunCommand { .. }
            | ControlRequest::SetTool { .. }
            | ControlRequest::Select { .. } => {
                let after = self.sent;
                self.sent += 1;
                let reply = self.counted(on_reply);
                self.app_calls.push_back(AppCall {
                    after,
                    request,
                    reply,
                });
            }
            ControlRequest::ListControls => self.others.push(Other::List {
                reply: on_reply,
                after: self.sent,
                slot: None,
            }),
            ControlRequest::Wait {
                until: WaitUntil::InputDrawn,
                limit_s,
            } => self.others.push(Other::Drawn {
                reply: on_reply,
                target: self.sent,
                answered: None,
                deadline: Instant::now() + Duration::from_secs_f64(limit_s),
            }),
            ControlRequest::Wait {
                until: WaitUntil::Seconds(seconds),
                limit_s,
            } => self.others.push(Other::Seconds {
                reply: on_reply,
                after: self.sent,
                seconds,
                limit_s,
                until: None,
            }),
            _ => self.app_calls.push_back(AppCall {
                after: self.sent,
                request,
                reply: on_reply,
            }),
        }
    }

    /// Hands over the requests for the application that can run now, oldest first.
    ///
    /// A request waits until every change sent before it has been answered. A change of the
    /// application (run command, set tool, select) is held back like any other request, and the
    /// mouse and keys calls behind it wait for its answer.
    pub(crate) fn take_app_calls(&mut self) -> Vec<(ControlRequest, Reply)> {
        let mut ready = Vec::new();
        while self
            .app_calls
            .front()
            .is_some_and(|call| self.answered.load(Ordering::SeqCst) >= call.after)
        {
            if let Some(call) = self.app_calls.pop_front() {
                ready.push((call.request, call.reply));
            }
        }
        ready
    }

    /// Makes the oldest waiting change the current one. A call that presses a button waits, before
    /// it starts, until its press cannot be read as the second click of the last simulated one;
    /// the control it names is located and the real pointer is shut out only after that wait.
    fn start_next(&mut self, ctx: &egui::Context) {
        let answered = self.answered.load(Ordering::SeqCst);
        let now = ctx.input(|input| input.time);
        if self.waiting.front().is_none_or(|next| {
            next.after > answered
                || (presses_button(&next.request) && self.presses_too_soon(ctx, now))
        }) {
            return;
        }
        let Some(Waiting { request, reply, .. }) = self.waiting.pop_front() else {
            return;
        };
        let stage = if control_name(&request).is_some() {
            Stage::Tree(None)
        } else {
            match plan(&request, None) {
                Ok(steps) => Stage::Steps { steps, last: None },
                Err(error) => {
                    self.finish(reply, Err(error));
                    return;
                }
            }
        };
        let mut hold = lock(&self.hold);
        hold.call_active = matches!(request, ControlRequest::Mouse { .. });
        if hold.call_active {
            let down =
                |button: &PointerButton| ctx.input(|input| input.pointer.button_down(*button));
            let held = hold.buttons.clone();
            hold.real_down = REAL_BUTTONS
                .iter()
                .copied()
                .filter(|button| down(button) && !held.contains(button))
                .collect();
        }
        drop(hold);
        self.current = Some(Active {
            request,
            reply,
            stage,
            quiet: false,
        });
    }

    /// Replies to a change and counts it as answered. The real pointer works again from the next
    /// frame.
    fn finish(&mut self, reply: Reply, result: ControlReply) {
        lock(&self.hold).call_active = false;
        self.answered.fetch_add(1, Ordering::SeqCst);
        reply(result);
    }

    /// `reply` wrapped so that answering it counts one more change as answered.
    fn counted(&self, reply: Reply) -> Reply {
        let answered = Arc::clone(&self.answered);
        Box::new(move |result| {
            answered.fetch_add(1, Ordering::SeqCst);
            reply(result);
        })
    }

    /// Moves the current change one frame on: asks for the tree, sends the next step, or answers
    /// once the last step's frame and the one after it have been drawn and no view is `unanswered`:
    /// still works out what the input has met.
    fn advance(&mut self, ctx: &egui::Context, strings: &Strings, unanswered: bool) {
        let Some(mut active) = self.current.take() else {
            return;
        };
        let call_mods = match &active.request {
            ControlRequest::Mouse { modifiers, .. } => {
                egui_modifiers(*modifiers, Platform::current())
            }
            _ => Modifiers::NONE,
        };
        let is_keys = matches!(active.request, ControlRequest::Keys(_));
        let is_wheel = matches!(
            active.request,
            ControlRequest::Mouse {
                action: MouseAction::Wheel { .. },
                ..
            }
        );
        match &mut active.stage {
            Stage::Tree(slot) => {
                let Some(asked) = slot.as_ref() else {
                    *slot = Some(ask_tree(ctx));
                    self.current = Some(active);
                    return;
                };
                let Some(tree) = lock(asked).take() else {
                    self.current = Some(active);
                    return;
                };
                let name = control_name(&active.request).unwrap_or_default().to_owned();
                let controls = tree.as_ref().map(controls::list).unwrap_or_default();
                let planned = controls::locate(ctx, &controls, &name)
                    .map_err(|refusal| {
                        ControlError::Refused(refusal_text(strings, &refusal, &name))
                    })
                    .and_then(|centre| plan(&active.request, Some(centre)));
                match planned {
                    Ok(steps) => {
                        active.stage = Stage::Steps { steps, last: None };
                        self.current = Some(active);
                    }
                    Err(error) => self.finish(active.reply, Err(error)),
                }
            }
            // One step goes into each drawn frame.
            Stage::Steps { .. } if self.stepped_in == Some(ctx.cumulative_pass_nr()) => {
                self.current = Some(active);
            }
            Stage::Steps { steps, last } => {
                let now = ctx.input(|input| input.time);
                if let Some(step) = steps.pop_front() {
                    self.stepped_in = Some(ctx.cumulative_pass_nr());
                    let done = Arc::new(AtomicBool::new(false));
                    *last = Some(Arc::clone(&done));
                    let trailing = is_keys && steps.is_empty();
                    self.send_step(ctx, step, (call_mods, trailing, now), done);
                    self.current = Some(active);
                } else if last.as_ref().is_none_or(|flag| flag.load(Ordering::SeqCst))
                    && !(is_wheel && ctx.input(|input| input.is_scrolling()))
                    && !unanswered
                {
                    // What the last step changed may give a view work in the frame after it.
                    if active.quiet {
                        self.finish(active.reply, Ok(ControlAnswer::Done));
                    } else {
                        active.quiet = true;
                        self.current = Some(active);
                    }
                } else {
                    active.quiet = false;
                    self.current = Some(active);
                }
            }
        }
    }

    /// Whether a press at input time `now` follows the last simulated release so closely that the
    /// toolkit or a view could count two calls as one double click. The place does not matter: a view
    /// may remember its last click through clicks outside it.
    fn presses_too_soon(&self, ctx: &egui::Context, now: f64) -> bool {
        let delay = ctx.options(|options| options.input_options.max_double_click_delay);
        self.last_release
            .is_some_and(|released| now - released <= delay.max(DOUBLE_CLICK_SECONDS))
    }

    /// Sends one step, with `(call_mods, trailing, now)`: the modifiers the call gives, whether
    /// the modifiers the held keys make follow the events in the same frame, and the input time.
    ///
    /// Every button and wheel event carries the call's modifiers and the held keys', as a real
    /// event does, and the modifiers go again at the start of every step because losing the window
    /// focus clears them. A call's own modifiers end in a step of their own, a frame after its
    /// last event, so the toolkit still holds them while it reads that event.
    fn send_step(
        &mut self,
        ctx: &egui::Context,
        mut step: Step,
        (call_mods, trailing, now): (Modifiers, bool, f64),
        done: Arc<AtomicBool>,
    ) {
        let mut hold = lock(&self.hold);
        let held = hold.modifiers();
        let key_mods = step
            .events
            .iter()
            .fold(call_mods, |all, event| match event {
                Event::Key { modifiers, .. } => all.plus(*modifiers),
                _ => all,
            });
        let carried = call_mods.plus(held);
        for event in &mut step.events {
            if let Event::PointerButton { modifiers, .. } | Event::MouseWheel { modifiers, .. } =
                event
            {
                *modifiers = carried;
            }
        }
        let first = if step.restore {
            held
        } else {
            key_mods.plus(held)
        };
        let mut events = vec![Event::ModifiersChanged(first)];
        hold.observe(&step.events);
        let releases = |event: &Event| matches!(event, Event::PointerButton { pressed: false, .. });
        if step.events.iter().any(releases) {
            self.last_release = Some(now);
        }
        events.extend(step.events);
        if trailing {
            events.push(Event::ModifiersChanged(hold.modifiers()));
        }
        drop(hold);
        if step.paste {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        submit(ctx, Request::ApplyEvents { events }, move |_| {
            done.store(true, Ordering::SeqCst);
        });
    }

    /// Ends every mouse, key, run command, set tool and select call that is queued or running,
    /// each with the refusal `ControlText::Ended`, and releases every held button and key and the
    /// modifiers a running call set. A call of another kind (a read, list, wait or picture)
    /// carries on. A command that has already run stays done. A step of a running call that was
    /// already handed to the toolkit still lands in the next frame; what it pressed is released
    /// right after it in that same frame, and the call presses nothing more.
    pub(crate) fn end_input_calls(&mut self, ctx: &egui::Context, strings: &Strings) {
        self.release_all(ctx);
        let text = strings.text(ControlText::Ended).to_owned();
        let ended = || Err(ControlError::Refused(text.clone()));
        for call in self.queue.take() {
            if is_change(&call.request) {
                (call.on_reply)(ended());
            } else {
                self.enqueue(ctx, call);
            }
        }
        for waiting in std::mem::take(&mut self.waiting) {
            self.finish(waiting.reply, ended());
        }
        for call in std::mem::take(&mut self.app_calls) {
            if is_change(&call.request) {
                (call.reply)(ended());
            } else {
                self.app_calls.push_back(call);
            }
        }
        let running = matches!(
            self.current.as_ref().map(|active| &active.request),
            Some(ControlRequest::Mouse { .. } | ControlRequest::Keys(_))
        );
        if running && let Some(active) = self.current.take() {
            self.finish(active.reply, ended());
        }
    }

    /// Releases every held button and key, now, and lets the real mouse work again. While a mouse
    /// or key call runs, the modifiers it set are cleared too, also when nothing else is held.
    pub(crate) fn release_all(&mut self, ctx: &egui::Context) {
        let mut events = lock(&self.hold).release_all();
        let input_running = matches!(
            self.current.as_ref().map(|active| &active.request),
            Some(ControlRequest::Mouse { .. } | ControlRequest::Keys(_))
        );
        if events.is_empty() && input_running {
            events.push(Event::ModifiersChanged(Modifiers::NONE));
        }
        if events.is_empty() {
            return;
        }
        submit(ctx, Request::ApplyEvents { events }, |_| {});
    }

    /// Answers the requests that run beside the changes once they can be.
    fn advance_others(&mut self, ctx: &egui::Context) {
        // Input time stands still while no frame is drawn, so the waits run on the clock.
        let now = Instant::now();
        let pass = ctx.cumulative_pass_nr();
        let others = std::mem::take(&mut self.others);
        let answered = self.answered.load(Ordering::SeqCst);
        for other in others {
            match other {
                Other::List { reply, after, slot } => {
                    if answered < after {
                        self.others.push(Other::List { reply, after, slot });
                        continue;
                    }
                    let Some(asked) = slot else {
                        self.others.push(Other::List {
                            reply,
                            after,
                            slot: Some(ask_tree(ctx)),
                        });
                        continue;
                    };
                    let tree = lock(&asked).take();
                    match tree {
                        None => self.others.push(Other::List {
                            reply,
                            after,
                            slot: Some(asked),
                        }),
                        Some(tree) => {
                            let list = tree
                                .as_ref()
                                .map(controls::list)
                                .unwrap_or_default()
                                .into_iter()
                                .map(|Control { info, .. }| info)
                                .collect();
                            reply(Ok(ControlAnswer::Controls(list)));
                        }
                    }
                }
                Other::Drawn {
                    reply,
                    target,
                    answered: earlier,
                    deadline,
                } => {
                    if earlier.is_some_and(|seen| pass > seen) {
                        reply(Ok(ControlAnswer::Waited { reached: true }));
                    } else if now >= deadline {
                        reply(Ok(ControlAnswer::Waited { reached: false }));
                    } else {
                        ctx.request_repaint_after(deadline - now);
                        self.others.push(Other::Drawn {
                            reply,
                            target,
                            answered: earlier.or((answered >= target).then_some(pass)),
                            deadline,
                        });
                    }
                }
                Other::Seconds {
                    reply,
                    after,
                    seconds,
                    limit_s,
                    until,
                } => {
                    let until = match until {
                        Some(until) => until,
                        None if answered >= after => {
                            now + Duration::from_secs_f64(seconds.min(limit_s))
                        }
                        None => {
                            self.others.push(Other::Seconds {
                                reply,
                                after,
                                seconds,
                                limit_s,
                                until: None,
                            });
                            continue;
                        }
                    };
                    if now >= until {
                        reply(Ok(ControlAnswer::Waited {
                            reached: seconds <= limit_s,
                        }));
                    } else {
                        ctx.request_repaint_after(until - now);
                        self.others.push(Other::Seconds {
                            reply,
                            after,
                            seconds,
                            limit_s,
                            until: Some(until),
                        });
                    }
                }
            }
        }
        if !self.others.is_empty() {
            ctx.request_repaint();
        }
    }

    /// Releases what is held once no call has run for the hold limit, counted over all callers.
    /// A call the application still carries out, such as a wait or a picture, is a
    /// call that runs: `service_busy` says that one does.
    fn keep_or_release_holds(&mut self, ctx: &egui::Context, now: f64, service_busy: bool) {
        let calls = self.current.is_some()
            || !self.waiting.is_empty()
            || !self.others.is_empty()
            || !self.app_calls.is_empty()
            || service_busy;
        if calls || !lock(&self.hold).any() {
            self.idle_since = None;
            return;
        }
        let since = *self.idle_since.get_or_insert(now);
        let left = HOLD_LIMIT_S - (now - since);
        if left <= 0.0 {
            self.idle_since = None;
            self.release_all(ctx);
        } else {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
    }
}

/// Asks for a frame of the root window, also while it is hidden.
pub(crate) fn wake(ctx: &egui::Context) {
    ctx.send_viewport_cmd_to(
        egui::ViewportId::ROOT,
        egui::ViewportCommand::RequestPaintWhileHidden,
    );
    ctx.request_repaint();
}
