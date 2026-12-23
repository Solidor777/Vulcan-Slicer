// SPDX-License-Identifier: AGPL-3.0-only
//! A submitted task: the side that waits for it and the side that runs it.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Instant;

use crate::Queue;
use crate::pool::{Deliver, Job, Shared};

/// Why a task or a loop stopped early: its `Task` was cancelled or dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// How a task ended.
#[derive(Debug, PartialEq, Eq)]
pub enum TaskEnd<T> {
    /// The work returned this value.
    Done(T),
    /// The task was cancelled before its work returned.
    Cancelled,
    /// The work panicked with this text.
    Panicked(String),
}

/// What the two sides of a task read and write while it runs.
#[derive(Default)]
struct Control {
    cancelled: AtomicBool,
    /// The bits of the `f32` share done.
    progress: AtomicU32,
}

/// The handle of a submitted task. Dropping it cancels the task.
pub struct Task<T> {
    end: Receiver<TaskEnd<T>>,
    control: Arc<Control>,
}

impl<T: Send + 'static> Task<T> {
    /// The queue entry that runs `work`, and the handle that receives its end.
    pub(crate) fn create(
        pool: &Arc<Shared>,
        queue: Queue,
        name: &'static str,
        work: impl FnOnce(&TaskContext) -> T + Send + 'static,
    ) -> (Job, Task<T>) {
        let (sender, end) = sync_channel(1);
        let control = Arc::new(Control::default());
        let context = TaskContext {
            pool: Arc::clone(pool),
            queue,
            name,
            control: Arc::clone(&control),
        };
        let run = move || {
            let ended = context.run(work);
            let deliver: Deliver = Box::new(move || {
                // The send fails only when the `Task` is gone and nobody wants the end.
                let _ = sender.send(ended);
            });
            Some(deliver)
        };
        let job = Job {
            queue,
            name,
            counted: true,
            submitted: Instant::now(),
            run: Box::new(run),
        };
        (job, Task { end, control })
    }
}

impl<T> Task<T> {
    /// The end of the task, once: `None` while it waits or runs, and after it was taken.
    pub fn try_take(&mut self) -> Option<TaskEnd<T>> {
        self.end.try_recv().ok()
    }

    /// Blocks until the task ends. After `try_take` has taken the end, this is `Cancelled`.
    pub fn wait(self) -> TaskEnd<T> {
        self.end.recv().unwrap_or(TaskEnd::Cancelled)
    }

    /// Asks the task to stop. A waiting task does not start; a running one stops at its next
    /// check.
    pub fn cancel(&self) {
        self.control.cancelled.store(true, Ordering::Relaxed);
    }

    /// The share of the work done, as the task last reported it, 0 to 1.
    pub fn progress(&self) -> f32 {
        f32::from_bits(self.control.progress.load(Ordering::Relaxed))
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// What a running task uses to report, to stop and to run loops on other workers.
pub struct TaskContext {
    pub(crate) pool: Arc<Shared>,
    pub(crate) queue: Queue,
    pub(crate) name: &'static str,
    control: Arc<Control>,
}

impl TaskContext {
    /// Reports the share of the work done, 0 to 1.
    pub fn set_progress(&self, share: f32) {
        let bits = share.to_bits();
        self.control.progress.store(bits, Ordering::Relaxed);
    }

    /// Fails when the task is cancelled. Long work calls this between pieces.
    pub fn check(&self) -> Result<(), Cancelled> {
        if self.control.cancelled.load(Ordering::Relaxed) {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    fn run<T>(&self, work: impl FnOnce(&TaskContext) -> T) -> TaskEnd<T> {
        if self.check().is_err() {
            return TaskEnd::Cancelled;
        }
        match catch_unwind(AssertUnwindSafe(|| work(self))) {
            Ok(value) if self.check().is_ok() => TaskEnd::Done(value),
            Ok(_) => TaskEnd::Cancelled,
            Err(payload) => TaskEnd::Panicked(panic_text(payload.as_ref())),
        }
    }
}

/// The message of a panic.
fn panic_text(payload: &(dyn Any + Send)) -> String {
    let text = payload.downcast_ref::<&str>().copied();
    let text = text.or_else(|| payload.downcast_ref::<String>().map(String::as_str));
    text.unwrap_or("panic without a message").to_owned()
}
