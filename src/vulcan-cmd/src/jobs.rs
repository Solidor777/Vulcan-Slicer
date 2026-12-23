// SPDX-License-Identifier: AGPL-3.0-only
//! Jobs: the work of job commands, running on the worker pool.
//!
//! A job has two parts. Its work runs on a worker and has no access to the project. When the work
//! is done, it hands back a finish, which the thread that owns the session runs.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use vulcan_graph::Message;
use vulcan_io::MeshStore;
use vulcan_task::{Pool, Queue, Task, TaskContext, TaskEnd};

use crate::command::plain;
use crate::{CommandContext, CommandError, CommandId, Session, Shapes};

#[cfg(test)]
mod tests;

/// The number of ended jobs that stay listed.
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

/// The work of one job.
pub struct JobWork {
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
    /// The work on the pool.
    task: Task<Result<JobFinish, CommandError>>,
    /// The parts the work writes to.
    parts: Arc<Mutex<Vec<JobPart>>>,
}

impl Running {
    /// Copies the progress of the work into the job's info.
    fn refresh(&mut self) {
        self.info.parts.clone_from(&lock(&self.parts));
        let parts = &self.info.parts;
        self.info.progress = if parts.is_empty() {
            self.task.progress()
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
        let task = pool.submit(work.queue, "command.job", move |context| {
            run(&progress, context)
        });
        let info = JobInfo {
            id,
            command,
            label,
            progress: 0.0,
            parts,
            state: JobState::Running,
        };
        self.running.push(Running {
            info,
            project,
            task,
            parts: shared,
        });
        id
    }

    /// Cancels the job `id`. Its finish never runs. `false` when no such job is running.
    pub fn cancel(&mut self, id: JobId) -> bool {
        let Some(at) = self.running.iter().position(|job| job.info.id == id) else {
            return false;
        };
        let mut job = self.running.remove(at);
        job.task.cancel();
        job.refresh();
        job.info.state = JobState::Cancelled;
        self.keep(job.info);
        true
    }

    /// Marks the ended job `id` as failed for `reason`: its finish did not succeed.
    pub(crate) fn fail(&mut self, id: JobId, reason: Message) {
        if let Some(job) = self.ended.iter_mut().find(|job| job.id == id) {
            job.state = JobState::Failed(reason);
        }
    }

    /// Updates the progress of the running jobs and takes those whose work has ended, each with
    /// the number of its project and its finish or its error. A cancelled job is never among
    /// them.
    pub fn take_ended(&mut self) -> Vec<(JobId, u64, Result<JobFinish, CommandError>)> {
        let mut taken = Vec::new();
        for mut job in std::mem::take(&mut self.running) {
            let end = job.task.try_take();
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
            taken.push((job.info.id, job.project, result));
            self.keep(job.info);
        }
        taken
    }

    /// Every listed job: the ended ones, then the running ones.
    pub fn iter(&self) -> impl Iterator<Item = &JobInfo> {
        let running = self.running.iter().map(|job| &job.info);
        self.ended.iter().chain(running)
    }

    /// Lists `info` as ended and drops the oldest ended job over the limit.
    fn keep(&mut self, info: JobInfo) {
        self.ended.push_back(info);
        if self.ended.len() > ENDED_KEPT {
            self.ended.pop_front();
        }
    }
}
