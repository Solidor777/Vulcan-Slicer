// SPDX-License-Identifier: GPL-3.0-only
//! Answering the control requests that need no window.

use std::time::{Duration, Instant};

use vulcan_geom::{Box3, placed_bounds};
use vulcan_graph::eval::StepState;
use vulcan_graph::history_list::{HistoryRow, history_rows};
use vulcan_graph::scene::{self, MODEL, PLATE};
use vulcan_graph::{Message, ObjectId, ParamValues, Value};
use vulcan_profile::Kind;
use vulcan_resin::print::{grey_png, picture_png};
use vulcan_task::{Queue, Task, TaskEnd};

use crate::control::{
    CommandInfo, CommandRan, ControlAnswer, ControlError, ControlReply, ControlRequest,
    CrashedProject, ObjectFilter, PendingCall, Picture, ProjectInfo, ProjectState, ResultInfo,
    Texts, WaitUntil, object_changes,
};
use crate::engine::{Engine, Ran};
use crate::engine::{project_name, unknown_step};
use crate::objects::is_attached;
use crate::problems::message;
use crate::slice::{self, ExposurePicture, Measured, NO_SLICE, SliceState};
use crate::steps::step_kinds;
use crate::{CommandBody, CommandId, JobId, JobState, ListRow, Selection};

/// A call that waits for work on a worker.
pub(crate) struct WorkerCall {
    /// The reply, once the work has ended.
    poll: Box<dyn FnMut() -> Option<ControlReply> + Send>,
    /// Receives the reply.
    on_reply: Box<dyn FnOnce(ControlReply) + Send>,
}

impl WorkerCall {
    /// A call answered with what `task` gives, as `answer` words it, and refused with `failed`
    /// when it gives nothing.
    fn new<T: Send + 'static>(
        task: Task<Option<T>>,
        answer: fn(T) -> ControlAnswer,
        failed: &'static str,
        on_reply: Box<dyn FnOnce(ControlReply) + Send>,
    ) -> WorkerCall {
        WorkerCall::checked(task, move |made| Ok(answer(made)), failed, on_reply)
    }

    /// As [`new`](WorkerCall::new), where `answer` can refuse what `task` gives.
    fn checked<T: Send + 'static>(
        mut task: Task<Option<T>>,
        answer: impl Fn(T) -> ControlReply + Send + 'static,
        failed: &'static str,
        on_reply: Box<dyn FnOnce(ControlReply) + Send>,
    ) -> WorkerCall {
        let poll = move || {
            Some(match task.try_take()? {
                TaskEnd::Done(Some(made)) => answer(made),
                TaskEnd::Done(None) | TaskEnd::Cancelled | TaskEnd::Panicked(_) => {
                    Err(refused(failed.to_owned()))
                }
            })
        };
        WorkerCall {
            poll: Box::new(poll),
            on_reply,
        }
    }
}

/// A call that waits for a state.
pub(crate) struct Waiting {
    /// The state waited for.
    until: WaitUntil,
    /// When the wait was asked for.
    since: Instant,
    /// The longest wait.
    limit: Duration,
    /// Receives the reply.
    on_reply: Box<dyn FnOnce(ControlReply) + Send>,
}

impl Engine {
    /// Answers the call, at once or, for a wait, from a later `pump`. A call that needs a window
    /// is handed back.
    pub fn answer(&mut self, call: PendingCall) -> Option<PendingCall> {
        if call.request.needs_window() {
            return Some(call);
        }
        let PendingCall { request, on_reply } = call;
        let reply = match request {
            ControlRequest::ListCommands => Ok(ControlAnswer::Commands(self.command_list())),
            ControlRequest::ListStepKinds => Ok(ControlAnswer::StepKinds(step_kinds(
                self.session().registry().catalog(),
            ))),
            ControlRequest::RunCommand { command, params } => self.run_answer(&command, &params),
            ControlRequest::ReadProject { objects } => {
                Ok(ControlAnswer::Project(self.project_state(&objects)))
            }
            ControlRequest::Select { objects } => self.select(objects),
            ControlRequest::ListJobs => Ok(self.job_list()),
            ControlRequest::CancelJob { job } => {
                if self.cancel_job(JobId::from_raw(job)) {
                    Ok(ControlAnswer::Done)
                } else {
                    Err(refused(format!("No job {job} is running.")))
                }
            }
            ControlRequest::ReadHistory => Ok(self.history_list()),
            ControlRequest::ReadResult { model, step } => self.result_info(model, step),
            ControlRequest::ReadProfiles => Ok(self.profile_list()),
            ControlRequest::ReadSlice { plate, figures } => self.slice_answer(plate, figures),
            ControlRequest::ReadLayer {
                plate,
                layer,
                longest_side,
                exposure,
            } => match self.draw_layer(plate, layer, exposure, longest_side) {
                Ok(task) => {
                    let answer = |drawn: ExposurePicture| {
                        drawn.map(ControlAnswer::Picture).map_err(|(layer, count)| {
                            let s = if count == 1 { "" } else { "s" };
                            refused(format!("Layer {layer} has {count} exposure{s}."))
                        })
                    };
                    let failed = "The layer could not be drawn.";
                    let call = WorkerCall::checked(task, answer, failed, on_reply);
                    self.worker_calls.push(call);
                    return None;
                }
                Err(error) => Err(error),
            },
            ControlRequest::MeasureLayer {
                plate,
                layer,
                from,
                to,
            } => match self.measure_layer(plate, layer, from, to) {
                Ok(task) => {
                    let failed = "The layer could not be drawn.";
                    let call = WorkerCall::new(task, ControlAnswer::Measured, failed, on_reply);
                    self.worker_calls.push(call);
                    return None;
                }
                Err(error) => Err(error),
            },
            ControlRequest::ReadPrintPicture { plate, picture } => {
                match self.print_picture(plate, picture) {
                    Ok(task) => {
                        let failed = "The picture could not be made.";
                        let call = WorkerCall::new(task, ControlAnswer::Picture, failed, on_reply);
                        self.worker_calls.push(call);
                        return None;
                    }
                    Err(error) => Err(error),
                }
            }
            ControlRequest::ReadAllLayers { plate } => match self.all_layers_picture(plate) {
                Ok(task) => {
                    let failed = "The picture could not be made.";
                    let call = WorkerCall::new(task, ControlAnswer::Picture, failed, on_reply);
                    self.worker_calls.push(call);
                    return None;
                }
                Err(error) => Err(error),
            },
            ControlRequest::ReadIssues { plate } => self.issues_answer(plate),
            ControlRequest::FindSpot {
                model,
                from,
                direction,
            } => match self.find_spot(model, from, direction) {
                Ok(task) => {
                    let failed = "The model could not be read.";
                    let call = WorkerCall::new(task, ControlAnswer::Spot, failed, on_reply);
                    self.worker_calls.push(call);
                    return None;
                }
                Err(why) => Err(refused(why)),
            },
            ControlRequest::ReadSupports {
                model,
                step,
                with_tips,
            } => match self.read_supports(model, step, with_tips) {
                Ok(task) => {
                    let failed = "The supports could not be read.";
                    let call = WorkerCall::new(task, ControlAnswer::Supports, failed, on_reply);
                    self.worker_calls.push(call);
                    return None;
                }
                Err(why) => Err(refused(why)),
            },
            ControlRequest::Wait { until, limit_s } => {
                self.start_wait(until, limit_s, on_reply);
                return None;
            }
            // Every other request needs a window.
            request => return Some(PendingCall { request, on_reply }),
        };
        on_reply(reply);
        None
    }

    /// Every command, in registration order, with what can be run and why not.
    fn command_list(&self) -> Vec<CommandInfo> {
        let session = self.session();
        let registry = session.registry();
        let platform = session.keymap().platform();
        session
            .command_statuses()
            .into_iter()
            .filter_map(|status| {
                let def = registry.command(&status.id)?;
                let reason = session
                    .disabled_reason(&status.id)
                    .map(|message| registry.text(&message));
                Some(CommandInfo {
                    id: status.id.to_string(),
                    label: status.label,
                    params: def.params.clone(),
                    shortcut: status.shortcut.map(|chord| chord.label(platform)),
                    can_run: status.enabled,
                    reason,
                    job: matches!(def.body, CommandBody::Job(_)),
                })
            })
            .collect()
    }

    /// Runs the command with exactly the values given and reports what it changed.
    fn run_answer(&mut self, command: &CommandId, params: &ParamValues) -> ControlReply {
        let editor = self.session().editor();
        let before = editor.document().clone();
        let depth = editor.history().undo_len();
        let project = self.session().project();
        let ran = self
            .run(command, params, None)
            .map_err(|error| refused(self.session().registry().text(&error.message())))?;
        let editor = self.session().editor();
        let history = editor.history();
        let recorded = project == self.session().project() && history.undo_len() > depth;
        let undo = history
            .undo_label()
            .filter(|_| recorded)
            .map(|label| self.session().registry().text(label));
        Ok(ControlAnswer::Ran(CommandRan {
            undo,
            changes: object_changes(&before, editor.document()),
            // A job has said nothing yet: what the session holds is of an earlier run.
            status: if matches!(ran, Ran::Job(_)) {
                String::new()
            } else {
                let session = self.session();
                let said = session.said().iter();
                let said = said.map(|message| session.registry().text(message));
                said.collect::<Vec<_>>().join(" ")
            },
            job: match ran {
                Ran::Done => None,
                Ran::Job(id) => Some(id.raw()),
            },
        }))
    }

    /// The sentences of `messages`.
    fn texts<'a>(&self, messages: impl IntoIterator<Item = &'a Message>) -> Texts {
        Texts::of(self.session().registry(), messages)
    }

    /// The project, the objects `filter` lets through and what is wrong with it.
    fn project_state(&self, filter: &ObjectFilter) -> ProjectState {
        let session = self.session();
        let objects = session
            .editor()
            .document()
            .objects()
            .filter(|object| match filter {
                ObjectFilter::All => true,
                ObjectFilter::Kind(kind) => object.kind() == kind,
                ObjectFilter::Ids(ids) => ids.contains(&object.id()),
            })
            .cloned()
            .collect();
        let crashed = self
            .crashed()
            .iter()
            .map(|run| CrashedProject {
                id: run.id.clone(),
                project: run.project.clone(),
                time_ms: run.time_ms,
            })
            .collect();
        let document = session.editor().document();
        let attached = document
            .objects()
            .map(|object| object.id())
            .filter(|&id| is_attached(document, id))
            .filter_map(|id| {
                match document
                    .object(id)?
                    .value(&vulcan_graph::built_in_name("parent"))
                {
                    Some(&Value::Ref(Some(parent))) => Some((id, parent)),
                    _ => None,
                }
            })
            .collect();
        let problems = self.problems();
        let texts = self.texts(problems.iter().flat_map(|problem| {
            let labels = problem.fixes.iter().map(|fix| &fix.label);
            std::iter::once(&problem.text).chain(labels)
        }));
        ProjectState {
            project: ProjectInfo {
                name: project_name(session.path()),
                path: session.path().map(ToOwned::to_owned),
                modified: session.editor().is_modified(),
            },
            objects,
            selection: session.selection().ids().to_vec(),
            status: String::new(),
            shown: session.shown().clone(),
            templates: session.view_state().templates.clone(),
            tools: self.tools().clone(),
            attached,
            crashed,
            problems,
            texts,
        }
    }

    /// Every saved and built-in profile.
    fn profile_list(&self) -> ControlAnswer {
        let library = self.library();
        ControlAnswer::Profiles {
            machines: library.all(Kind::Machine).to_vec(),
            resins: library.all(Kind::Resin).to_vec(),
        }
    }

    /// The plate a call names, or else the first one.
    fn plate_named(&self, plate: Option<ObjectId>) -> Result<ObjectId, ControlError> {
        let document = self.session().editor().document();
        let is_plate = |object: &&vulcan_graph::Object| object.kind().to_string() == PLATE;
        match plate {
            Some(id) => document.object(id).filter(is_plate),
            None => document.objects().find(is_plate),
        }
        .map(vulcan_graph::Object::id)
        .ok_or_else(|| refused("There is no such plate.".to_owned()))
    }

    fn slice_answer(&self, plate: Option<ObjectId>, figures: bool) -> ControlReply {
        let mut info = self.slice(self.plate_named(plate)?);
        if !figures {
            info.figures = Default::default();
        }
        let state = match &info.state {
            SliceState::Stopped { why } => why.as_ref(),
            SliceState::OutOfDate { why } => Some(why),
            SliceState::Nothing | SliceState::Running | SliceState::Ready => None,
        };
        let refusals = [&info.cannot_slice, &info.cannot_save];
        let refusals = refusals.into_iter().flatten().flat_map(|refusal| {
            let label = refusal.fix.as_ref().map(|fix| &fix.label);
            std::iter::once(&refusal.why).chain(label)
        });
        let texts = self.texts(state.into_iter().chain(refusals));
        let view = self.session().layer_view();
        let peel = self.session().peel_value();
        Ok(ControlAnswer::Slice(Box::new(info), texts, view, peel))
    }

    /// The issues of a plate, with the words of their buttons.
    fn issues_answer(&self, plate: Option<ObjectId>) -> ControlReply {
        let plate = self.plate_named(plate)?;
        let list = self.issues(plate);
        let rows = self.list_rows(plate);
        let problems = rows.iter().filter_map(|row| match row {
            ListRow::Problem(problem) => Some(problem),
            _ => None,
        });
        let fixes = list.issues.iter().flat_map(|issue| &issue.fixes);
        let texts = self.texts(
            fixes
                .map(|fix| &fix.label)
                .chain(problems.flat_map(|problem| {
                    let labels = problem.fixes.iter().map(|fix| &fix.label);
                    std::iter::once(&problem.text).chain(labels)
                })),
        );
        Ok(ControlAnswer::Issues(
            list,
            texts,
            self.session().issue_view(),
            self.balance(plate),
            rows,
        ))
    }

    /// Starts to measure on a layer for a call.
    fn measure_layer(
        &self,
        plate: Option<ObjectId>,
        layer: u32,
        from: [f64; 2],
        to: Option<[f64; 2]>,
    ) -> Result<Task<Option<Measured>>, ControlError> {
        let plate = self.plate_named(plate)?;
        slice::lock(&self.slices)
            .measure(self.pool(), plate, layer, from, to)
            .map_err(|why| refused(self.session().registry().text(&why)))
    }

    /// Starts to pack a picture of the print file for a call.
    fn print_picture(
        &self,
        plate: Option<ObjectId>,
        picture: u32,
    ) -> Result<Task<Option<Picture>>, ControlError> {
        let plate = self.plate_named(plate)?;
        let pictures = self.slice(plate).pictures;
        let at = picture as usize;
        if self.all_layers(plate).is_none() {
            let why = self.session().registry().text(&message(NO_SLICE));
            return Err(refused(why));
        }
        if at >= pictures.len() {
            let count = pictures.len();
            return Err(refused(format!(
                "There is no picture {picture}: the print file has {count}."
            )));
        }
        Ok(self
            .pool()
            .submit(Queue::LivePreview, "slice.print_picture", move |_| {
                vulcan_prof::scope!(crate::CMD, "slice.print_picture");
                let held = &pictures[at];
                let [width, height] = held.size;
                Some(Picture {
                    width,
                    height,
                    png: picture_png(held),
                })
            }))
    }

    /// Starts to pack the picture of all layers for a call.
    fn all_layers_picture(
        &self,
        plate: Option<ObjectId>,
    ) -> Result<Task<Option<Picture>>, ControlError> {
        let plate = self.plate_named(plate)?;
        let all = self.all_layers(plate).ok_or_else(|| {
            let why = self.session().registry().text(&message(NO_SLICE));
            refused(why)
        })?;
        Ok(self
            .pool()
            .submit(Queue::LivePreview, "slice.all_layers", move |_| {
                vulcan_prof::scope!(crate::CMD, "slice.all_layers");
                let [width, height] = all.size;
                Some(Picture {
                    width,
                    height,
                    png: grey_png(all.size, &all.share),
                })
            }))
    }

    /// Starts to draw the picture of a layer for a call.
    fn draw_layer(
        &self,
        plate: Option<ObjectId>,
        layer: u32,
        exposure: Option<u32>,
        longest_side: u32,
    ) -> Result<Task<Option<ExposurePicture>>, ControlError> {
        let plate = self.plate_named(plate)?;
        // No layer has more exposures than a `u8` counts, so a higher number is one it lacks.
        let exposure = exposure.map(|exposure| u8::try_from(exposure).unwrap_or(u8::MAX));
        slice::lock(&self.slices)
            .draw_picture(self.pool(), plate, layer, exposure, longest_side)
            .map_err(|why| refused(self.session().registry().text(&why)))
    }

    /// Replies to the calls whose work has ended.
    pub(crate) fn answer_worker_calls(&mut self) {
        for mut call in std::mem::take(&mut self.worker_calls) {
            match (call.poll)() {
                Some(reply) => (call.on_reply)(reply),
                None => self.worker_calls.push(call),
            }
        }
    }

    /// Replaces the selection. Refused, with nothing changed, when an id names no object.
    fn select(&mut self, objects: Vec<ObjectId>) -> ControlReply {
        let document = self.session().editor().document();
        let missing: Vec<String> = objects
            .iter()
            .filter(|&&id| document.object(id).is_none())
            .map(ToString::to_string)
            .collect();
        if !missing.is_empty() {
            let list = missing.join(", ");
            return Err(refused(format!("There are no objects {list}.")));
        }
        self.session.set_selection(Selection::from_ids(objects));
        Ok(ControlAnswer::Done)
    }

    fn job_list(&self) -> ControlAnswer {
        let jobs: Vec<_> = self.jobs().iter().cloned().collect();
        let texts = self.texts(jobs.iter().flat_map(|job| {
            let failed = match &job.state {
                JobState::Failed(reason) => Some(reason),
                _ => None,
            };
            let parts = job.parts.iter().filter_map(|part| part.error.as_ref());
            std::iter::once(&job.label)
                .chain(failed)
                .chain(parts)
                .chain(&job.said)
        }));
        ControlAnswer::Jobs(jobs, texts)
    }

    /// The history list with every branch open.
    fn history_list(&self) -> ControlAnswer {
        let history = self.session().editor().history();
        let open = history.entries().map(|entry| entry.id()).collect();
        let rows = history_rows(history, &open);
        let texts = self.texts(rows.iter().filter_map(|row| match row {
            HistoryRow::Entry { label, .. } => Some(label),
            HistoryRow::SideBranch { .. } => None,
        }));
        ControlAnswer::History(rows, texts)
    }

    fn result_info(&self, model: ObjectId, step: Option<ObjectId>) -> ControlReply {
        let document = self.session().editor().document();
        let steps = document
            .object(model)
            .filter(|object| object.kind().to_string() == MODEL)
            .map(|_| scene::steps_of(document, model))
            .ok_or_else(|| refused(format!("There is no model {model}.")))?;
        let step = step
            .or(steps.last().copied())
            .filter(|step| steps.contains(step))
            .ok_or_else(|| refused(format!("The model {model} has no such step.")))?;
        let info = self.evaluator().state(model, step);
        let bodies = self.evaluator().bodies(model, Some(step)).ok();
        let bodies = bodies.as_ref().map_or(&[][..], |made| &made.bodies);
        let size_mm = bodies
            .iter()
            .filter_map(|body| placed_bounds(&body.mesh, &body.placement))
            .reduce(Box3::union)
            .map(|around| around.size().to_array());
        let error = match &info.state {
            StepState::Failed(why) => Some(why.clone()),
            StepState::Unknown => Some(unknown_step()),
            _ => None,
        };
        let texts = self.texts(info.warnings.iter().chain(error.as_ref()));
        Ok(ControlAnswer::Result(ResultInfo {
            size_mm,
            triangles: bodies.iter().map(|body| body.mesh.faces.len() as u64).sum(),
            facts: info.facts,
            time_ms: info.time.map(|time| time.as_secs_f64() * 1000.0),
            up_to_date: matches!(info.state, StepState::Ready | StepState::Off),
            warnings: info.warnings,
            places: info.places,
            error,
            texts,
        }))
    }

    fn start_wait(
        &mut self,
        until: WaitUntil,
        limit_s: f64,
        on_reply: Box<dyn FnOnce(ControlReply) + Send>,
    ) {
        if let WaitUntil::JobDone(job) = until
            && !self
                .jobs()
                .iter()
                .any(|info| info.id == JobId::from_raw(job))
        {
            on_reply(Err(refused(format!("There is no job {job}."))));
            return;
        }
        let since = Instant::now();
        let limit = seconds(limit_s);
        let due = match until {
            WaitUntil::Seconds(wait) => limit.min(seconds(wait)),
            _ => limit,
        };
        self.waits.push(Waiting {
            until,
            since,
            limit,
            on_reply,
        });
        self.wake_at(since + due);
        self.answer_waits();
    }

    /// Replies to the waits whose state is reached or whose limit has passed.
    pub(crate) fn answer_waits(&mut self) {
        let mut next: Option<Instant> = None;
        for wait in std::mem::take(&mut self.waits) {
            let passed = wait.since.elapsed();
            let reached = match wait.until {
                // A wait that needs a window never gets here.
                WaitUntil::InputDrawn => true,
                WaitUntil::StepsReady => self.is_settled(),
                WaitUntil::JobDone(job) => !self
                    .jobs()
                    .iter()
                    .any(|info| info.id == JobId::from_raw(job) && info.state == JobState::Running),
                WaitUntil::Seconds(wait) => passed >= seconds(wait),
            };
            if reached || passed >= wait.limit {
                (wait.on_reply)(Ok(ControlAnswer::Waited { reached }));
                continue;
            }
            let due = match wait.until {
                WaitUntil::Seconds(seconds_asked) => wait.limit.min(seconds(seconds_asked)),
                _ => wait.limit,
            };
            let at = wait.since + due;
            next = Some(next.map_or(at, |next| next.min(at)));
            self.waits.push(wait);
        }
        if let Some(at) = next {
            self.wake_at(at);
        }
    }
}

/// The duration of `seconds`, at most a day; none for a number that is not positive.
fn seconds(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds.min(86_400.0)).unwrap_or_default()
}

fn refused(text: String) -> ControlError {
    ControlError::Refused(text)
}
