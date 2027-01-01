// SPDX-License-Identifier: AGPL-3.0-only
//! The worker threads and the queues that feed them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, PoisonError};
use std::time::{Duration, Instant};

use thread_priority::{ThreadPriority, ThreadPriorityValue, set_current_thread_priority};
use vulcan_prof::{ScopeGuard, Site, site};

use crate::{PoolStats, QueueStats, Task, TaskContext};

#[cfg(test)]
mod tests;

vulcan_prof::group!(TASK, "task");

/// The span from submission to start of a task, by queue.
static WAIT_SITES: [Site; QUEUES] = [
    site!("task.wait.render"),
    site!("task.wait.interface"),
    site!("task.wait.live_preview"),
    site!("task.wait.slicing"),
    site!("task.wait.background"),
];

/// How many queues there are.
pub(crate) const QUEUES: usize = 5;

/// How many of the first queues a screen worker reads.
const SCREEN_QUEUES: usize = 2;

/// The cross-platform thread priority, of 0 to 99, that is below normal on every system.
const BELOW_NORMAL: u8 = 30;

/// The queues, in the order a free worker reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Queue {
    /// Work the next picture waits for.
    Render,
    /// Work a panel of the window waits for.
    Interface,
    /// Work for what is on screen.
    LivePreview,
    /// Slicing a plate.
    Slicing,
    /// Everything that can wait.
    Background,
}

/// How many workers a pool has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolConfig {
    /// All worker threads.
    pub workers: usize,
    /// Those of them that take only `Render` and `Interface` work, at normal priority. The others
    /// take work from every queue, at below-normal priority.
    pub screen_workers: usize,
}

impl Default for PoolConfig {
    /// One worker fewer than the processors, at least one. Two of eight or more workers are
    /// screen workers, one of two to seven, none of a single worker.
    fn default() -> PoolConfig {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        let workers = processors.saturating_sub(1).max(1);
        let screen_workers = match workers {
            8.. => 2,
            2.. => 1,
            _ => 0,
        };
        PoolConfig {
            workers,
            screen_workers,
        }
    }
}

/// Hands the result of a finished task to its `Task`.
pub(crate) type Deliver = Box<dyn FnOnce() + Send>;

/// One entry of a queue.
pub(crate) struct Job {
    pub(crate) queue: Queue,
    pub(crate) name: &'static str,
    /// Whether the job is a submitted task, which the statistics count, and not a loop helper.
    pub(crate) counted: bool,
    pub(crate) submitted: Instant,
    /// The work; a submitted task returns how to deliver its result.
    pub(crate) run: Box<dyn FnOnce() -> Option<Deliver> + Send>,
}

#[derive(Default)]
struct State {
    queues: [VecDeque<Job>; QUEUES],
    running: [usize; QUEUES],
    longest_wait: [Duration; QUEUES],
    /// The name of the task each worker runs.
    workers: Vec<Option<&'static str>>,
    closed: bool,
}

type Waker = Arc<dyn Fn() + Send + Sync>;

/// What the workers, the pool handles and the running tasks share.
pub(crate) struct Shared {
    state: Mutex<State>,
    work: Condvar,
    screen_work: Condvar,
    /// A bit for each queue that holds a job, for loops to read without the lock.
    queued: AtomicU32,
    waker: Mutex<Option<Waker>>,
    pub(crate) workers: usize,
}

impl Shared {
    pub(crate) fn push(&self, job: Job) {
        self.insert(job, VecDeque::push_back);
    }

    /// Puts `job` ahead of the others of its queue.
    pub(crate) fn push_first(&self, job: Job) {
        self.insert(job, VecDeque::push_front);
    }

    /// Whether a job waits in a queue that is read before `queue`.
    pub(crate) fn waits_before(&self, queue: Queue) -> bool {
        self.queued.load(Ordering::Relaxed) & ((1 << queue as u32) - 1) != 0
    }

    fn insert(&self, job: Job, put: fn(&mut VecDeque<Job>, Job)) {
        let queue = job.queue as usize;
        {
            let mut state = lock(&self.state);
            put(&mut state.queues[queue], job);
            self.queued.fetch_or(1 << queue, Ordering::Relaxed);
        }
        self.work.notify_one();
        if queue < SCREEN_QUEUES {
            self.screen_work.notify_one();
        }
    }
}

/// Locks a mutex; no code panics while it holds one of this crate's locks halfway through a change.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends the workers when the last `Pool` is dropped.
struct Handle(Arc<Shared>);

impl Drop for Handle {
    fn drop(&mut self) {
        lock(&self.0.state).closed = true;
        self.0.work.notify_all();
        self.0.screen_work.notify_all();
    }
}

/// A fixed set of worker threads fed by ordered queues. Clones share the workers. When the last
/// clone is dropped, the workers finish the queued work and end.
#[derive(Clone)]
pub struct Pool {
    handle: Arc<Handle>,
}

impl Pool {
    /// Starts the workers.
    pub fn new(config: PoolConfig) -> Pool {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                workers: vec![None; config.workers],
                ..State::default()
            }),
            work: Condvar::new(),
            screen_work: Condvar::new(),
            queued: AtomicU32::new(0),
            waker: Mutex::new(None),
            workers: config.workers,
        });
        for index in 0..config.workers {
            let shared = Arc::clone(&shared);
            let screen = index < config.screen_workers;
            std::thread::spawn(move || work(&shared, index, screen));
        }
        Pool {
            handle: Arc::new(Handle(shared)),
        }
    }

    /// Puts `work` at the end of `queue`. Dropping the returned `Task` cancels it.
    pub fn submit<T: Send + 'static>(
        &self,
        queue: Queue,
        name: &'static str,
        work: impl FnOnce(&TaskContext) -> T + Send + 'static,
    ) -> Task<T> {
        let (job, task) = Task::create(&self.handle.0, queue, name, work);
        self.handle.0.push(job);
        task
    }

    /// Drops `value` on a worker, for a value whose release takes long. It waits in the
    /// `Background` queue.
    pub fn discard<T: Send + 'static>(&self, value: T) {
        self.handle.0.push(Job {
            queue: Queue::Background,
            name: "task.discard",
            counted: false,
            submitted: Instant::now(),
            run: Box::new(move || {
                drop(value);
                None
            }),
        });
    }

    /// Sets the function a worker calls whenever a task ends.
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        *lock(&self.handle.0.waker) = Some(Arc::new(wake));
    }

    /// What waits and runs at this moment.
    pub fn stats(&self) -> PoolStats {
        let state = lock(&self.handle.0.state);
        let queues = std::array::from_fn(|queue| {
            let waiting = || state.queues[queue].iter().filter(|job| job.counted);
            let oldest = waiting().next().map(|job| job.submitted.elapsed());
            QueueStats {
                waiting: waiting().count(),
                running: state.running[queue],
                longest_wait: state.longest_wait[queue].max(oldest.unwrap_or_default()),
            }
        });
        PoolStats {
            queues,
            workers: state.workers.clone(),
        }
    }
}

fn lower_priority() {
    static REFUSED: Once = Once::new();
    let lowered = ThreadPriorityValue::try_from(BELOW_NORMAL).and_then(|value| {
        set_current_thread_priority(ThreadPriority::Crossplatform(value))
            .map_err(|error| error.to_string())
    });
    if let Err(error) = lowered {
        REFUSED.call_once(|| tracing::warn!("cannot lower the priority of a worker: {error}"));
    }
}

/// Asks Windows never to slow this thread to save power.
///
/// Unless a thread says so, Windows guesses how much it matters. It then keeps the threads of a
/// program whose window is not in front on the slow cores of a processor that has fast and slow
/// ones, where a below-normal thread gets no time while other programs fill those cores.
///
/// Source: Microsoft, `SetThreadInformation` and `THREAD_POWER_THROTTLING_STATE`: a control mask
/// with the execution speed bit and an empty state mask turn the throttling off.
#[cfg(windows)]
fn keep_full_speed() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
        THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
        ThreadPowerThrottling,
    };

    static REFUSED: Once = Once::new();
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: the pointer is to a live value of the type that the information class names, with
    // its size, and the call keeps neither.
    let set = unsafe {
        SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        )
    };
    if set == 0 {
        let error = std::io::Error::last_os_error();
        REFUSED.call_once(|| tracing::warn!("a worker may run on slow cores only: {error}"));
    }
}

fn work(shared: &Shared, index: usize, screen: bool) {
    #[cfg(windows)]
    keep_full_speed();
    if !screen {
        lower_priority();
    }
    while let Some(job) = next_job(shared, index, screen) {
        run_job(shared, index, job);
    }
}

/// Waits for the oldest job of the first queue that has one; `None` when the pool is closed.
fn next_job(shared: &Shared, index: usize, screen: bool) -> Option<Job> {
    let (wake, queues) = if screen {
        (&shared.screen_work, SCREEN_QUEUES)
    } else {
        (&shared.work, QUEUES)
    };
    let mut state = lock(&shared.state);
    loop {
        let mut read = state.queues.iter_mut().take(queues);
        if let Some(job) = read.find_map(VecDeque::pop_front) {
            let queue = job.queue as usize;
            if state.queues[queue].is_empty() {
                shared.queued.fetch_and(!(1 << queue), Ordering::Relaxed);
            }
            state.workers[index] = Some(job.name);
            if job.counted {
                state.running[queue] += 1;
                state.longest_wait[queue] = state.longest_wait[queue].max(job.submitted.elapsed());
            }
            return Some(job);
        }
        if state.closed {
            return None;
        }
        state = wake.wait(state).unwrap_or_else(PoisonError::into_inner);
    }
}

fn run_job(shared: &Shared, index: usize, job: Job) {
    let queue = job.queue as usize;
    if job.counted {
        let waited = u64::try_from(job.submitted.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let start = vulcan_prof::now_ns().saturating_sub(waited);
        let site = &WAIT_SITES[queue];
        vulcan_prof::record_track_span(vulcan_prof::WAIT_TRACK, &TASK, site, 0, start, waited);
    }
    let deliver = {
        let name = job.name;
        let _scope = ScopeGuard::enter_named(&TASK, move || name);
        (job.run)()
    };
    {
        let mut state = lock(&shared.state);
        state.workers[index] = None;
        if job.counted {
            state.running[queue] -= 1;
        }
    }
    if let Some(deliver) = deliver {
        deliver();
        let wake = lock(&shared.waker).clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}
