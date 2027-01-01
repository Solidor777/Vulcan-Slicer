// SPDX-License-Identifier: AGPL-3.0-only
//! Parallel loops over fixed chunks. The caller claims chunks from an atomic counter and works on
//! them itself, helped by whichever workers come free, so a loop never waits for a free worker
//! (self-scheduling: Tang and Yew, "Processor self-scheduling for multiple nested parallel loops",
//! 1986). Between chunks, a helper leaves the loop while work of an earlier queue waits, and comes
//! back to it through the queue of the loop. The caller stays to the end.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Instant;

use crate::pool::{Job, Shared, lock};
use crate::{Cancelled, Queue, TaskContext};

#[cfg(test)]
mod tests;

/// The work of one loop, borrowed from the stack of its caller. A helper passes true, and gets true
/// back when it left chunks behind for more urgent work.
type Work = &'static (dyn Fn(bool) -> bool + Sync);

/// What the caller of a loop and its helpers share.
struct Gate {
    state: Mutex<GateState>,
    left: Condvar,
}

struct GateState {
    /// `None` once the loop has closed.
    work: Option<Work>,
    /// Helpers inside `work`.
    helpers: usize,
    /// The first panic of a helper.
    panic: Option<Box<dyn Any + Send>>,
}

impl Gate {
    /// Works on the loop until it has no chunk left to claim. True when it stopped before that.
    fn help(&self) -> bool {
        let work = {
            let mut state = lock(&self.state);
            let Some(work) = state.work else {
                return false;
            };
            state.helpers += 1;
            work
        };
        let ended = catch_unwind(AssertUnwindSafe(|| work(true)));
        let mut state = lock(&self.state);
        state.helpers -= 1;
        self.left.notify_all();
        match ended {
            Ok(left) => left,
            Err(payload) => {
                state.panic.get_or_insert(payload);
                false
            }
        }
    }

    /// Lets no further helper in, waits for those inside and returns the panic of one.
    fn close(&self) -> Option<Box<dyn Any + Send>> {
        let mut state = lock(&self.state);
        state.work = None;
        while state.helpers > 0 {
            state = self
                .left
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.panic.take()
    }
}

/// The queue entry that brings a worker into the loop behind `gate`.
fn helper(pool: &Arc<Shared>, gate: Arc<Gate>, queue: Queue, name: &'static str) -> Job {
    let pool = Arc::clone(pool);
    Job {
        queue,
        name,
        counted: false,
        submitted: Instant::now(),
        run: Box::new(move || {
            if gate.help() {
                // Ahead of the tasks that have not started: this loop has.
                pool.push_first(helper(&pool, gate, queue, name));
            }
            None
        }),
    }
}

impl TaskContext {
    /// Calls `f` with the number and the items of every chunk of `chunk` items, on this worker and
    /// on free ones, and returns the results in chunk order.
    pub fn map_chunks<T: Sync, R: Send>(
        &self,
        items: &[T],
        chunk: usize,
        f: impl Fn(usize, &[T]) -> R + Sync,
    ) -> Result<Vec<R>, Cancelled> {
        let chunks: Vec<&[T]> = items.chunks(chunk).collect();
        let results: Vec<Mutex<Option<R>>> = chunks.iter().map(|_| Mutex::new(None)).collect();
        self.run_chunks(chunks.len(), &|at| {
            let result = f(at, chunks[at]);
            *lock(&results[at]) = Some(result);
        })?;
        let results = results.into_iter();
        Ok(results
            .filter_map(|slot| slot.into_inner().unwrap_or_else(PoisonError::into_inner))
            .collect())
    }

    /// Like `map_chunks`, for a function that changes the items in place.
    pub fn for_chunks_mut<T: Send>(
        &self,
        items: &mut [T],
        chunk: usize,
        f: impl Fn(usize, &mut [T]) + Sync,
    ) -> Result<(), Cancelled> {
        let chunks: Vec<Mutex<Option<&mut [T]>>> = items
            .chunks_mut(chunk)
            .map(|part| Mutex::new(Some(part)))
            .collect();
        self.run_chunks(chunks.len(), &|at| {
            let part = lock(&chunks[at]).take();
            if let Some(part) = part {
                f(at, part);
            }
        })
    }

    /// Calls `run` once for each number below `count`, unless the task is cancelled.
    fn run_chunks(&self, count: usize, run: &(dyn Fn(usize) + Sync)) -> Result<(), Cancelled> {
        self.check()?;
        let next = AtomicUsize::new(0);
        let claim = |helper: bool| {
            while self.check().is_ok() {
                if helper
                    && self.pool.waits_before(self.queue)
                    && next.load(Ordering::Relaxed) < count
                {
                    return true;
                }
                let at = next.fetch_add(1, Ordering::Relaxed);
                if at >= count {
                    break;
                }
                run(at);
            }
            false
        };
        let work: &(dyn Fn(bool) -> bool + Sync) = &claim;
        // SAFETY: only the lifetime changes. A helper reaches `work` through the gate alone, and
        // this function neither returns nor passes on a panic before `Gate::close` has removed
        // the reference and waited for every helper that took it.
        let work = unsafe { std::mem::transmute::<&(dyn Fn(bool) -> bool + Sync), Work>(work) };
        let gate = Arc::new(Gate {
            state: Mutex::new(GateState {
                work: Some(work),
                helpers: 0,
                panic: None,
            }),
            left: Condvar::new(),
        });
        for _ in 1..count.min(self.pool.workers) {
            let gate = Arc::clone(&gate);
            self.pool
                .push(helper(&self.pool, gate, self.queue, self.name));
        }
        let own = catch_unwind(AssertUnwindSafe(|| claim(false)));
        let helper = gate.close();
        if let Some(payload) = own.err().or(helper) {
            resume_unwind(payload);
        }
        self.check()
    }
}
