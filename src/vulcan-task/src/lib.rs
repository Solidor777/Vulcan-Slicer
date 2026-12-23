// SPDX-License-Identifier: AGPL-3.0-only
//! The worker pool, its task queues and the parallel loops.

mod loops;
mod pool;
mod stats;
mod task;

pub use pool::{Pool, PoolConfig, Queue};
pub use stats::{PoolStats, QueueStats};
pub use task::{Cancelled, Task, TaskContext, TaskEnd};
