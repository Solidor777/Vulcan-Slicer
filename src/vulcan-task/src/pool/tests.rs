// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the queues and the workers.

use std::sync::mpsc::{Sender, channel};

use super::*;
use crate::TaskEnd;

fn pool(workers: usize, screen_workers: usize) -> Pool {
    Pool::new(PoolConfig {
        workers,
        screen_workers,
    })
}

/// Occupies a worker with a background task until the returned sender sends.
fn hold(pool: &Pool) -> (Sender<()>, Task<()>) {
    let (release, held) = channel();
    let (started, busy) = channel();
    let task = pool.submit(Queue::Background, "hold", move |_| {
        started.send(()).expect("the test waits for this");
        held.recv().expect("the test releases the worker");
    });
    busy.recv().expect("a worker takes the task");
    (release, task)
}

#[test]
fn waiting_work_starts_in_the_order_of_the_queues() {
    let pool = pool(1, 0);
    let (release, held) = hold(&pool);
    let (log, ran) = channel();
    let submitted = [
        Queue::Background,
        Queue::Slicing,
        Queue::LivePreview,
        Queue::Render,
    ];
    let tasks: Vec<Task<()>> = submitted
        .into_iter()
        .flat_map(|queue| [queue; 10])
        .map(|queue| {
            let log = log.clone();
            pool.submit(queue, "log", move |_| {
                log.send(queue).expect("the test reads this");
            })
        })
        .collect();
    release.send(()).expect("the held task waits");
    let order: Vec<Queue> = ran.iter().take(40).collect();
    let expected = [
        Queue::Render,
        Queue::LivePreview,
        Queue::Slicing,
        Queue::Background,
    ];
    assert_eq!(order, expected.map(|queue| [queue; 10]).concat());
    drop((held, tasks));
}

#[test]
fn a_panic_in_a_task_leaves_the_worker_alive() {
    let pool = pool(1, 0);
    let failed = pool.submit(Queue::Background, "panic", |_| -> () { panic!("broken") });
    assert_eq!(failed.wait(), TaskEnd::Panicked("broken".to_owned()));
    let next = pool.submit(Queue::Background, "next", |_| 7);
    assert_eq!(next.wait(), TaskEnd::Done(7));
}

#[test]
fn a_screen_worker_leaves_slicing_and_background_work_alone() {
    let pool = pool(2, 1);
    let (release, held) = hold(&pool);
    let mut waiting = pool.submit(Queue::Background, "waiting", |_| ());
    let mut slicing = pool.submit(Queue::Slicing, "slicing", |_| ());
    let render = pool.submit(Queue::Render, "render", |_| ());
    assert_eq!(render.wait(), TaskEnd::Done(()));
    assert_eq!(waiting.try_take(), None);
    assert_eq!(slicing.try_take(), None);
    assert_eq!(pool.stats().queues[Queue::Background as usize].waiting, 1);
    release.send(()).expect("the held task waits");
    assert_eq!(slicing.wait(), TaskEnd::Done(()));
    assert_eq!(waiting.wait(), TaskEnd::Done(()));
    drop(held);
}
