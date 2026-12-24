// SPDX-License-Identifier: AGPL-3.0-only
//! Jobs: the work of job commands, running on the worker pool.
//!
//! A job has two parts. Its work runs on a worker and has no access to the project. When the work
//! is done, it hands back a finish, which the thread that owns the session runs.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use vulcan_graph::Message;
use vulcan_io::MeshStore;
use vulcan_task::{Pool, Queue, Task, TaskContext, TaskEnd};

use crate::command::plain;
use crate::{CommandContext, CommandError, CommandId, Session, Shapes};

#[cfg(test)]
mod tests;

/// The number of ended jobs that stay listed once they are finished.
const ENDED_KEPT: usize = 50;

/// What the start of a job command reads.
#[derive(Clone, Copy)]
pub struct JobStart<'a> {
    /// The session the command runs in.
    pub session: &'a Session,
    /// The evaluated shapes.
    pub shapes: &'a dyn Shapes,
    /// The meshes of the project.
    pub meshes: &'a Arc<MeshStore>,
}

/// What a worker runs for one job.
type JobRun = dyn FnOnce(&JobProgress, &TaskContext) -> Result<JobFinish, CommandError> + Send;

/// What a job touches, which decides how it runs beside others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// Its finish edits the open project.
    Edit,
    /// Its finish puts another project in place of the open one. Starting one cancels the one
    /// before it.
    Replace,
    /// It writes the project's file. One runs at a time, in the order they were started.
    Save,
    /// It writes another file.
    Export,
}

/// The work of one job.
pub struct JobWork {
    /// What the job touches.
    pub kind: JobKind,
    /// The queue the work waits in.
    pub queue: Queue,
    /// The names of the parts that report their own progress, such as one per file.
    pub parts: Vec<String>,
    /// Runs on a worker.
    pub work: Box<JobRun>,
}

/// What a job does with its result, on the thread that owns the session. The edits it makes
/// become one history entry.
pub type JobFinish = Box<dyn FnOnce(&mut CommandContext<'_>) -> Result<(), CommandError> + Send>;

/// Where the work of a job reports the progress of its parts.
#[derive(Debug, Clone)]
pub struct JobProgress {
    /// The parts, shared with the list of jobs.
    parts: Arc<Mutex<Vec<JobPart>>>,
}

impl JobProgress {
    /// Sets the done share, 0 to 1, of the part at `index`.
    pub fn part(&self, index: usize, share: f32) {
        if let Some(part) = lock(&self.parts).get_mut(index) {
            part.progress = share;
        }
    }

    /// Records why the part at `index` failed.
    pub fn fail_part(&self, index: usize, reason: Message) {
        if let Some(part) = lock(&self.parts).get_mut(index) {
            part.error = Some(reason);
        }
    }
}

fn submit(pool: &Pool, queue: Queue, command: &CommandId, run: Unsubmitted) -> Submitted {
    pool.submit(queue, task_name(command), run)
}

/// The pool's name for the jobs of `command`, which is its id. The pool takes names that last as
/// long as the program, so each id is kept once.
fn task_name(command: &CommandId) -> &'static str {
    static NAMES: Mutex<BTreeMap<CommandId, &str>> = Mutex::new(BTreeMap::new());
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    names
        .entry(command.clone())
        .or_insert_with(|| command.to_string().leak())
}

/// The parts, also when a worker stopped on a fault while it held them.
fn lock(parts: &Mutex<Vec<JobPart>>) -> MutexGuard<'_, Vec<JobPart>> {
    parts.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The number of a job, never given twice by one `Jobs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(u64);

impl JobId {
    /// The id with the number `raw`, for requests that name a job by number.
    pub fn from_raw(raw: u64) -> JobId {
        JobId(raw)
    }

    /// The number of the job.
    pub fn raw(self) -> u64 {
        self.0
    }
}

/// What is known about one job.
#[derive(Debug, Clone, PartialEq)]
pub struct JobInfo {
    /// The job's number.
    pub id: JobId,
    /// The command that started it.
    pub command: CommandId,
    /// The text that names the job.
    pub label: Message,
    /// The done share, 0 to 1.
    pub progress: f32,
    /// The parts of the job.
    pub parts: Vec<JobPart>,
    /// Where the job stands.
    pub state: JobState,
    /// What a job that is done has to say, such as what its file does not hold.
    pub said: Vec<Message>,
}

/// Where a job stands.
#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    /// The work waits or runs.
    Running,
    /// The work is done.
    Done,
    /// The work failed, for this reason.
    Failed(Message),
    /// The job was cancelled. It changed nothing.
    Cancelled,
}

/// One part of a job.
#[derive(Debug, Clone, PartialEq)]
pub struct JobPart {
    /// The part's name.
    pub name: String,
    /// The done share, 0 to 1.
    pub progress: f32,
    /// Why the part failed, if it did.
    pub error: Option<Message>,
}

/// A job whose work has not been taken yet.
struct Running {
    /// What is known about it.
    info: JobInfo,
    /// The number of the project it was started in.
    project: u64,
    /// What it touches.
    kind: JobKind,
    /// Its work.
    work: Work,
    /// The parts the work writes to.
    parts: Arc<Mutex<Vec<JobPart>>>,
}

/// The work of a job on the pool.
type Submitted = Task<Result<JobFinish, CommandError>>;

/// What the pool runs for one job, with the job's progress already bound.
type Unsubmitted = Box<dyn FnOnce(&TaskContext) -> Result<JobFinish, CommandError> + Send>;

/// Where the work of a job is.
enum Work {
    /// A save that waits for the save before it to end.
    Waiting(Queue, Unsubmitted),
    /// Given to the pool.
    Submitted(Submitted),
}

impl Running {
    /// Copies the progress of the work into the job's info.
    fn refresh(&mut self) {
        self.info.parts.clone_from(&lock(&self.parts));
        let parts = &self.info.parts;
        self.info.progress = if parts.is_empty() {
            match &self.work {
                Work::Waiting(..) => 0.0,
                Work::Submitted(task) => task.progress(),
            }
        } else {
            parts.iter().map(|part| part.progress).sum::<f32>() / parts.len() as f32
        };
    }
}

/// The running jobs and the last ended ones.
#[derive(Default)]
pub struct Jobs {
    /// The number of the job started last.
    last: u64,
    /// The jobs whose work has not been taken, oldest first.
    running: Vec<Running>,
    /// The ended jobs, in the order they ended.
    ended: VecDeque<JobInfo>,
    /// The work of a cancelled save that has not stopped yet and may still write.
    stopping: Option<Submitted>,
}

impl Jobs {
    /// Puts `work` on `pool` as a job of the command `command`, started in the project with the
    /// number `project`.
    pub fn start(
        &mut self,
        pool: &Pool,
        project: u64,
        command: CommandId,
        label: Message,
        work: JobWork,
    ) -> JobId {
        self.last += 1;
        let id = JobId(self.last);
        let parts: Vec<JobPart> = work
            .parts
            .into_iter()
            .map(|name| JobPart {
                name,
                progress: 0.0,
                error: None,
            })
            .collect();
        let shared = Arc::new(Mutex::new(parts.clone()));
        let progress = JobProgress {
            parts: Arc::clone(&shared),
        };
        let run = work.work;
        let run: Unsubmitted = Box::new(move |context| run(&progress, context));
        if work.kind == JobKind::Replace {
            let replaced: Vec<JobId> = self
                .running
                .iter()
                .filter(|job| job.kind == JobKind::Replace)
                .map(|job| job.info.id)
                .collect();
            for id in replaced {
                self.cancel(id);
            }
        }
        let info = JobInfo {
            id,
            command,
            label,
            progress: 0.0,
            parts,
            state: JobState::Running,
            said: Vec::new(),
        };
        let kind = work.kind;
        let work = match kind {
            JobKind::Save => Work::Waiting(work.queue, run),
            _ => Work::Submitted(submit(pool, work.queue, &info.command, run)),
        };
        self.running.push(Running {
            info,
            project,
            kind,
            work,
            parts: shared,
        });
        self.start_next_save(pool);
        id
    }

    /// Cancels the job `id`. Its finish never runs. `false` when no such job is running.
    pub fn cancel(&mut self, id: JobId) -> bool {
        let Some(at) = self.running.iter().position(|job| job.info.id == id) else {
            return false;
        };
        let mut job = self.running.remove(at);
        job.refresh();
        job.info.state = JobState::Cancelled;
        if let Work::Submitted(task) = job.work {
            task.cancel();
            if job.kind == JobKind::Save {
                self.stopping = Some(task);
            }
        }
        self.keep(job.info);
        true
    }

    /// Keeps `said` as the closing text of the ended job `id`.
    pub(crate) fn say(&mut self, id: JobId, said: &[Message]) {
        if let Some(job) = self.ended.iter_mut().find(|job| job.id == id) {
            job.said = said.to_vec();
        }
    }

    /// Marks the ended job `id` as cancelled: its result was not used.
    pub(crate) fn drop_result(&mut self, id: JobId) {
        if let Some(job) = self.ended.iter_mut().find(|job| job.id == id) {
            job.state = JobState::Cancelled;
        }
    }

    /// Marks the ended job `id` as failed for `reason`: its finish did not succeed.
    pub(crate) fn fail(&mut self, id: JobId, reason: Message) {
        if let Some(job) = self.ended.iter_mut().find(|job| job.id == id) {
            job.state = JobState::Failed(reason);
        }
    }

    /// Updates the progress of the running jobs and takes those whose work has ended, each with
    /// the number of its project, its kind and its finish or its error. A cancelled job is never
    /// among them. A save that waited for one that ended starts on `pool`.
    pub fn take_ended(
        &mut self,
        pool: &Pool,
    ) -> Vec<(JobId, u64, JobKind, Result<JobFinish, CommandError>)> {
        if let Some(task) = &mut self.stopping
            && task.try_take().is_some()
        {
            self.stopping = None;
        }
        // The jobs taken now stay listed until the next call, however many they are, so that the
        // caller can finish each one.
        self.ended
            .drain(..self.ended.len().saturating_sub(ENDED_KEPT));
        let mut taken = Vec::new();
        for mut job in std::mem::take(&mut self.running) {
            let end = match &mut job.work {
                Work::Waiting(..) => None,
                Work::Submitted(task) => task.try_take(),
            };
            job.refresh();
            let Some(end) = end else {
                self.running.push(job);
                continue;
            };
            let result = match end {
                TaskEnd::Done(result) => result,
                TaskEnd::Cancelled => {
                    job.info.state = JobState::Cancelled;
                    self.keep(job.info);
                    continue;
                }
                TaskEnd::Panicked(text) => {
                    tracing::error!(command = %job.info.command, %text, "a job panicked");
                    Err(CommandError::Failed(plain(
                        "The job stopped on an internal fault.".to_owned(),
                    )))
                }
            };
            job.info.state = match &result {
                Ok(_) => {
                    job.info.progress = 1.0;
                    JobState::Done
                }
                Err(error) => JobState::Failed(error.message()),
            };
            taken.push((job.info.id, job.project, job.kind, result));
            self.keep(job.info);
        }
        self.start_next_save(pool);
        taken
    }

    /// Gives the pool the oldest waiting save when no save can still be writing.
    fn start_next_save(&mut self, pool: &Pool) {
        if self.stopping.is_some() {
            return;
        }
        let Some(at) = self
            .running
            .iter()
            .position(|job| job.kind == JobKind::Save)
        else {
            return;
        };
        if matches!(self.running[at].work, Work::Submitted(_)) {
            return;
        }
        let job = self.running.remove(at);
        let work = match job.work {
            Work::Waiting(queue, run) => {
                Work::Submitted(submit(pool, queue, &job.info.command, run))
            }
            submitted => submitted,
        };
        self.running.insert(at, Running { work, ..job });
    }

    /// Every listed job: the ended ones, then the running ones.
    pub fn iter(&self) -> impl Iterator<Item = &JobInfo> {
        let running = self.running.iter().map(|job| &job.info);
        self.ended.iter().chain(running)
    }

    /// Lists `info` as ended.
    fn keep(&mut self, info: JobInfo) {
        self.ended.push_back(info);
    }
}
