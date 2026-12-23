// SPDX-License-Identifier: AGPL-3.0-only
//! What the pool is doing, for display.

use std::time::Duration;

use crate::pool::QUEUES;

/// The tasks of one queue. The helpers of parallel loops are not counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueStats {
    /// Tasks not started.
    pub waiting: usize,
    /// Tasks running.
    pub running: usize,
    /// The longest any task has waited for a worker since the pool started, waiting ones
    /// included.
    pub longest_wait: Duration,
}

/// A snapshot of a pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolStats {
    /// One entry per queue, indexed by `Queue as usize`.
    pub queues: [QueueStats; QUEUES],
    /// For each worker, the name of the task it works on.
    pub workers: Vec<Option<&'static str>>,
}
