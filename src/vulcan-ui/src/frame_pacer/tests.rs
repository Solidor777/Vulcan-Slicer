// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the frame rate cap, on made-up times.

use std::time::{Duration, Instant};

use super::{FramePacer, frame_interval};

/// `n` milliseconds.
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn the_interval_is_one_second_over_the_cap_within_the_allowed_range() {
    assert_eq!(frame_interval(50), ms(20));
    assert_eq!(frame_interval(0), ms(100));
    assert_eq!(frame_interval(u32::MAX), ms(1));
}

/// The first frame starts at once; a frame ready early waits for the rest of the interval.
#[test]
fn a_frame_that_is_ready_early_waits_until_it_is_due() {
    let start = Instant::now();
    let mut pacer = FramePacer::new();
    assert_eq!(pacer.wait(start, ms(20)), ms(0));
    assert_eq!(pacer.wait(start + ms(5), ms(20)), ms(15));
    assert_eq!(pacer.wait(start + ms(22), ms(20)), ms(18));
}

/// A frame that starts a little late does not move the frames after it: the next wait is
/// shorter by the lateness.
#[test]
fn a_late_frame_is_made_up_by_a_shorter_wait() {
    let start = Instant::now();
    let mut pacer = FramePacer::new();
    assert_eq!(pacer.wait(start, ms(20)), ms(0));
    assert_eq!(pacer.wait(start + ms(26), ms(20)), ms(0));
    assert_eq!(pacer.wait(start + ms(30), ms(20)), ms(10));
}

/// After a gap of an interval or more the schedule starts again: no burst of frames follows.
#[test]
fn a_gap_of_an_interval_or_more_restarts_the_schedule() {
    let start = Instant::now();
    let mut pacer = FramePacer::new();
    assert_eq!(pacer.wait(start, ms(20)), ms(0));
    assert_eq!(pacer.wait(start + ms(100), ms(20)), ms(0));
    assert_eq!(pacer.wait(start + ms(101), ms(20)), ms(19));
}

/// A raised cap takes effect at the next frame: the due time the slower cap left is dropped.
#[test]
fn a_raised_cap_does_not_wait_out_the_slower_interval() {
    let start = Instant::now();
    let mut pacer = FramePacer::new();
    assert_eq!(pacer.wait(start, ms(100)), ms(0));
    assert_eq!(pacer.wait(start + ms(1), ms(2)), ms(0));
    assert_eq!(pacer.wait(start + ms(2), ms(2)), ms(1));
}
