// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the parallel loops.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use crate::{Pool, PoolConfig, Queue, TaskEnd};

fn pool(workers: usize) -> Pool {
    Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    })
}

#[test]
fn loops_give_the_same_bytes_on_any_worker_count() {
    let run = |workers| {
        let task = pool(workers).submit(Queue::Background, "map", |context| {
            let items: Vec<u32> = (0..200_000).collect();
            context.map_chunks(&items, 1000, |at, part| {
                let sum: f32 = part.iter().map(|&item| (item as f32).sqrt()).sum();
                (at, sum.to_bits())
            })
        });
        task.wait()
    };
    let one = run(1);
    assert!(matches!(&one, TaskEnd::Done(Ok(results)) if results.len() == 200));
    assert_eq!(run(2), one);
    assert_eq!(run(7), one);
}

#[test]
fn a_loop_inside_a_task_finishes_on_one_worker() {
    let task = pool(1).submit(Queue::Background, "loop", |context| {
        let mut items = [1u32; 10];
        context.for_chunks_mut(&mut items, 3, |_, part| {
            part.iter_mut().for_each(|item| *item += 1);
        })?;
        context.map_chunks(&items, 3, |_, part| part.iter().sum::<u32>())
    });
    assert_eq!(task.wait(), TaskEnd::Done(Ok(vec![6, 6, 6, 2])));
}

#[test]
fn a_live_task_runs_while_every_worker_is_in_one_long_loop() {
    let pool = pool(3);
    let ran = Arc::new(AtomicUsize::new(0));
    let (started, busy) = channel();
    let slicing = {
        let ran = Arc::clone(&ran);
        pool.submit(Queue::Slicing, "slice", move |context| {
            context.map_chunks(&[1u32; 2000], 1, |at, part| {
                // The send fails once the test stops listening.
                started.send(std::thread::current().id()).ok();
                std::thread::sleep(Duration::from_millis(1));
                ran.fetch_add(1, Ordering::Relaxed);
                (at, part[0])
            })
        })
    };
    let mut inside = HashSet::new();
    while inside.len() < 3 {
        inside.insert(busy.recv().expect("all workers join the loop"));
    }
    let live = {
        let ran = Arc::clone(&ran);
        pool.submit(Queue::LivePreview, "look", move |_| {
            ran.load(Ordering::Relaxed)
        })
    };
    let TaskEnd::Done(before) = live.wait() else {
        panic!("the live task ends");
    };
    assert!(before < 1000, "the live task waited for {before} chunks");
    let TaskEnd::Done(Ok(results)) = slicing.wait() else {
        panic!("the loop ends");
    };
    assert!(results.into_iter().eq((0..2000).map(|at| (at, 1))));
    assert_eq!(ran.load(Ordering::Relaxed), 2000);
}

#[test]
fn cancel_stops_a_loop_between_chunks() {
    let (started, busy) = channel();
    let (release, held) = channel::<()>();
    let (count, counted) = channel();
    let task = pool(1).submit(Queue::Background, "loop", move |context| {
        let ran = AtomicUsize::new(0);
        let held = std::sync::Mutex::new(held);
        let result = context.map_chunks(&[0; 100], 1, |_, _| {
            ran.fetch_add(1, Ordering::Relaxed);
            started.send(()).expect("the test waits for this");
            let held = held.lock().expect("one chunk runs at a time");
            held.recv().expect("the test releases the chunk");
        });
        count
            .send((result.is_err(), ran.into_inner()))
            .expect("the test reads this");
    });
    busy.recv().expect("the first chunk starts");
    task.cancel();
    release.send(()).expect("the chunk waits");
    assert_eq!(task.wait(), TaskEnd::Cancelled);
    assert_eq!(counted.recv(), Ok((true, 1)));
}
