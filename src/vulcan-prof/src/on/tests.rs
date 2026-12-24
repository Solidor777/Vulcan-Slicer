// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the recorder. Sessions run one at a time in a process, so each test's session waits
//! for the others; every test uses group and scope names of its own.

use std::sync::mpsc;
use std::time::Duration;

use crate::{GpuTiming, SessionConfig};

/// The longest a test waits for something that must happen.
const BOUND: Duration = Duration::from_secs(20);

/// How long a test waits to see that something does not happen.
const QUIET: Duration = Duration::from_millis(200);

/// One span line of a profile, with its ids resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Recorded {
    /// The thread or track name.
    pub(crate) thread: String,
    /// The group name.
    pub(crate) group: String,
    /// The scope name.
    pub(crate) scope: String,
    /// The depth.
    pub(crate) depth: u16,
    /// The start, nanoseconds from the session's start.
    pub(crate) start: u64,
    /// The length, nanoseconds.
    pub(crate) len: u64,
}

impl Recorded {
    /// The end, nanoseconds from the session's start.
    fn end(&self) -> u64 {
        self.start + self.len
    }
}

/// The lines of the section of `text` whose heading starts with `heading`.
pub(crate) fn section<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    text.lines()
        .skip_while(|line| !line.starts_with(heading))
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter(|line| !line.starts_with('#'))
        .collect()
}

/// Every span line of `text`.
pub(crate) fn spans_of(text: &str) -> Vec<Recorded> {
    let names: Vec<(String, String)> = section(text, "# names")
        .iter()
        .map(|line| {
            let mut parts = line.split(' ');
            parts.next();
            let group = parts.next().unwrap().to_owned();
            (group, parts.next().unwrap().to_owned())
        })
        .collect();
    let threads: Vec<String> = section(text, "# threads")
        .iter()
        .map(|line| line.split(' ').nth(1).unwrap().to_owned())
        .collect();
    let mut last = vec![0_u64; threads.len()];
    section(text, "# spans")
        .iter()
        .map(|line| {
            let n: Vec<u64> = line.split(' ').map(|part| part.parse().unwrap()).collect();
            let thread = n[0] as usize;
            last[thread] += n[3];
            let (group, scope) = names[n[1] as usize].clone();
            Recorded {
                thread: threads[thread].clone(),
                group,
                scope,
                depth: n[2] as u16,
                start: last[thread],
                len: n[4],
            }
        })
        .collect()
}

/// The spans of `text` named `scope`.
fn named(text: &str, scope: &str) -> Vec<Recorded> {
    spans_of(text)
        .into_iter()
        .filter(|span| span.scope == scope)
        .collect()
}

/// A configuration that records only `groups` and writes no file.
fn only(groups: &[&str]) -> SessionConfig {
    SessionConfig {
        groups: Some(groups.iter().map(|name| (*name).to_owned()).collect()),
        ..SessionConfig::default()
    }
}

#[test]
fn a_scope_named_at_run_time_is_listed_by_name_and_queue_waits_are_not() {
    crate::group!(NAMED, "t_named");
    static WAIT: crate::Site = crate::site!("named.wait");
    let session = crate::start(only(&["t_named"]));
    for name in ["named.first", "named.second"] {
        let _scope = crate::ScopeGuard::enter_named(&NAMED, || name);
    }
    let waited_ns = 8_000_000_000;
    let start_ns = crate::now_ns();
    crate::record_track_span(crate::WAIT_TRACK, &NAMED, &WAIT, 0, start_ns, waited_ns);
    let slowest = crate::live().slowest;
    drop(session);
    let mut names: Vec<&str> = slowest.iter().map(|scope| scope.name).collect();
    names.sort_unstable();
    assert_eq!(names, ["named.first", "named.second"]);
}

#[test]
fn nested_scopes_record_depth_and_order() {
    crate::group!(NEST, "t_nest");
    let session = crate::start(only(&["t_nest"]));
    {
        crate::scope!(NEST, "nest.outer");
        {
            crate::scope!(NEST, "nest.inner");
        }
        {
            crate::scope!(NEST, "nest.inner");
        }
    }
    let text = session.finish().unwrap();
    assert!(text.starts_with("# vulcan profile 1\n"));
    let outer = named(&text, "nest.outer");
    let inner = named(&text, "nest.inner");
    assert_eq!(outer.len(), 1);
    assert_eq!(inner.len(), 2);
    assert_eq!(outer[0].depth, 0);
    assert_eq!(outer[0].group, "t_nest");
    for span in &inner {
        assert_eq!(span.depth, 1);
        assert!(span.start >= outer[0].start);
        assert!(span.end() <= outer[0].end());
    }
    assert!(inner[1].start >= inner[0].end());
    let all = spans_of(&text);
    let outer_at = all
        .iter()
        .position(|span| span.scope == "nest.outer")
        .unwrap();
    assert_eq!(all[outer_at + 1].scope, "nest.inner");
}

#[test]
fn a_group_that_is_off_records_nothing_and_does_not_break_the_chain() {
    crate::group!(ON, "t_chain_on");
    crate::group!(OFF, "t_chain_off");
    let session = crate::start(only(&["t_chain_on"]));
    {
        crate::scope!(ON, "chain.a");
        {
            crate::scope!(OFF, "chain.b");
            {
                crate::scope!(ON, "chain.c");
            }
        }
    }
    let text = session.finish().unwrap();
    assert_eq!(named(&text, "chain.a")[0].depth, 0);
    assert_eq!(named(&text, "chain.c")[0].depth, 1);
    assert!(named(&text, "chain.b").is_empty());
}

#[test]
fn scopes_outside_a_session_record_nothing() {
    crate::group!(EARLY, "t_early");
    {
        crate::scope!(EARLY, "early.before");
    }
    let session = crate::start(only(&["t_early"]));
    {
        crate::scope!(EARLY, "early.during");
    }
    let text = session.finish().unwrap();
    {
        crate::scope!(EARLY, "early.after");
    }
    assert!(named(&text, "early.before").is_empty());
    assert_eq!(named(&text, "early.during").len(), 1);
    assert!(named(&text, "early.after").is_empty());
}

#[test]
fn a_second_session_waits_for_the_first() {
    let first = crate::start(only(&[]));
    let (said, heard) = mpsc::channel();
    let second = std::thread::spawn(move || {
        said.send("starting").unwrap();
        let session = crate::start(only(&[]));
        said.send("started").unwrap();
        drop(session);
    });
    assert_eq!(heard.recv_timeout(BOUND), Ok("starting"));
    assert_eq!(
        heard.recv_timeout(QUIET),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    drop(first);
    assert_eq!(heard.recv_timeout(BOUND), Ok("started"));
    second.join().unwrap();
}

#[test]
fn spans_of_a_finished_thread_are_kept() {
    crate::group!(GONE, "t_gone");
    let session = crate::start(only(&["t_gone"]));
    std::thread::Builder::new()
        .name("gone worker".to_owned())
        .spawn(|| {
            crate::scope!(GONE, "gone.work");
        })
        .unwrap()
        .join()
        .unwrap();
    let text = session.finish().unwrap();
    let work = named(&text, "gone.work");
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].thread, "gone_worker");
}

#[test]
fn an_open_scope_is_left_out_and_finish_does_not_block() {
    crate::group!(HELD, "t_held");
    let session = crate::start(only(&["t_held"]));
    let (ready, is_ready) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        {
            crate::scope!(HELD, "held.closed");
        }
        crate::scope!(HELD, "held.open");
        ready.send(()).unwrap();
        released.recv_timeout(BOUND).unwrap();
    });
    is_ready.recv_timeout(BOUND).unwrap();
    let (done, is_done) = mpsc::channel();
    let finisher = std::thread::spawn(move || done.send(session.finish()).unwrap());
    let text = is_done.recv_timeout(BOUND).unwrap().unwrap();
    release.send(()).unwrap();
    holder.join().unwrap();
    finisher.join().unwrap();
    assert_eq!(named(&text, "held.closed").len(), 1);
    assert!(named(&text, "held.open").is_empty());
    // The scope that closed after the session ended is not carried into the next one.
    let next = crate::start(only(&["t_held"])).finish().unwrap();
    assert!(named(&next, "held.open").is_empty());
}

#[test]
fn groups_are_resolved_again_for_each_session() {
    crate::group!(AGAIN, "t_again");
    let run = || {
        crate::scope!(AGAIN, "again.work");
    };
    let first = crate::start(only(&[]));
    run();
    let first = first.finish().unwrap();
    let second = crate::start(only(&["t_again"]));
    run();
    let second = second.finish().unwrap();
    assert!(named(&first, "again.work").is_empty());
    assert_eq!(named(&second, "again.work").len(), 1);
}

#[test]
fn track_spans_land_on_their_track() {
    crate::group!(TRACK, "t_track");
    static DRAW: crate::Site = crate::site!("track.draw");
    let session = crate::start(only(&["t_track"]));
    let at = crate::now_ns();
    crate::record_track_span("gpu", &TRACK, &DRAW, 0, at, 1_500);
    let text = session.finish().unwrap();
    let draw = named(&text, "track.draw");
    assert_eq!(draw.len(), 1);
    assert_eq!(draw[0].thread, "gpu");
    assert_eq!(draw[0].len, 1_500);
}

#[test]
fn a_track_span_that_runs_past_the_end_of_the_clock_is_cut_there() {
    crate::group!(FAR, "t_far");
    static SPAN: crate::Site = crate::site!("far.span");
    let session = crate::start(only(&["t_far"]));
    crate::record_track_span("far", &FAR, &SPAN, 0, u64::MAX - 10, u64::MAX);
    let text = session.finish().unwrap();
    let span = named(&text, "far.span");
    assert_eq!(span.len(), 1);
    assert_eq!(span[0].len, 10);
}

#[test]
fn track_spans_too_long_to_sum_do_not_overflow_the_totals() {
    crate::group!(LONG, "t_long");
    static SPAN: crate::Site = crate::site!("long.span");
    let session = crate::start(only(&["t_long"]));
    crate::record_track_span("long", &LONG, &SPAN, 0, 0, u64::MAX);
    crate::record_track_span("long", &LONG, &SPAN, 0, 1, u64::MAX);
    let text = session.finish().unwrap();
    assert_eq!(named(&text, "long.span").len(), 2);
}

#[test]
fn the_frame_thread_is_listed_first() {
    crate::group!(FIRST, "t_first");
    let session = crate::start(only(&["t_first"]));
    std::thread::Builder::new()
        .name("first-helper".to_owned())
        .spawn(|| {
            crate::scope!(FIRST, "first.helper");
        })
        .unwrap()
        .join()
        .unwrap();
    crate::frame!();
    {
        crate::scope!(FIRST, "first.frame_work");
    }
    let text = session.finish().unwrap();
    let threads = section(&text, "# threads");
    let me = std::thread::current().name().unwrap().to_owned();
    assert_eq!(threads[0], format!("0 {me}"));
    assert!(threads.contains(&"1 first-helper"));
}

#[test]
fn an_unwritable_output_path_is_reported_not_panicked() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("temp")
        .join("prof-tests");
    std::fs::create_dir_all(&folder).unwrap();
    let blocker = folder.join("a-file");
    std::fs::write(&blocker, "x").unwrap();
    // Each error is read while its session still runs: the start of another test's session
    // clears it, and no other session starts before this one ends.
    let session = crate::start(SessionConfig {
        output: Some(blocker.join("profile.txt")),
        ..only(&[])
    });
    crate::write_now();
    let error = crate::last_write_error();
    let text = session.finish();
    let good = folder.join("made").join("profile.txt");
    let session = crate::start(SessionConfig {
        output: Some(good.clone()),
        ..only(&[])
    });
    crate::write_now();
    let no_error = crate::last_write_error();
    let written = session.finish().unwrap();
    let on_disk = std::fs::read_to_string(&good).unwrap();
    assert!(text.is_some());
    assert!(error.is_some_and(|error| error.contains("profile.txt")));
    assert_eq!(no_error, None);
    assert_eq!(on_disk, written);
}

/// The value of `key` in the header of `text`: the words after it, up to the next `;`.
fn header_value<'a>(text: &'a str, key: &str) -> &'a str {
    text.lines()
        .take(4)
        .flat_map(|line| line.trim_start_matches("# ").split("; "))
        .find_map(|part| part.strip_prefix(key))
        .unwrap_or_else(|| panic!("no {key} in the header"))
        .trim()
}

/// The rows of the frames table of `text`, each split into its numbers.
fn frame_rows(text: &str) -> Vec<Vec<f64>> {
    section(text, "# frames (ms)")
        .iter()
        .map(|line| line.split(' ').map(|part| part.parse().unwrap()).collect())
        .collect()
}

#[test]
fn timed_the_header_states_a_scope_cost() {
    let text = crate::start(only(&[])).finish().unwrap();
    let cost: u64 = header_value(&text, "scope cost")
        .strip_suffix(" ns")
        .unwrap()
        .parse()
        .unwrap();
    assert!(cost < 100_000, "{cost}");
    // The scopes that were timed leave nothing behind.
    assert!(section(&text, "# names").is_empty());
    assert!(spans_of(&text).is_empty());
}

#[test]
fn timed_the_budget_drops_the_spans_of_the_fastest_frames_first() {
    crate::group!(BUDGET, "t_budget");
    let session = crate::start(SessionConfig {
        span_budget: 40,
        ..only(&["t_budget"])
    });
    for frame in 0..20 {
        crate::frame!();
        crate::scope!(BUDGET, "budget.frame");
        {
            // Long enough to show in a table printed in thousandths of a millisecond.
            crate::scope!(BUDGET, "budget.a");
            let until = crate::now_ns() + 50_000;
            while crate::now_ns() < until {
                std::hint::spin_loop();
            }
        }
        {
            crate::scope!(BUDGET, "budget.b");
        }
        {
            crate::scope!(BUDGET, "budget.c");
            if frame == 5 || frame == 6 {
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    }
    let text = session.finish().unwrap();
    let rows = frame_rows(&text);
    let kept = named(&text, "budget.frame");
    let slow: Vec<&Recorded> = kept.iter().filter(|span| span.len >= 15_000_000).collect();
    // Every frame keeps its row, and the rows of the slow frames say so.
    assert_eq!(rows.len(), 20);
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row[2] >= 15.0, index == 5 || index == 6, "frame {index}");
        assert!(
            row[4] > 0.0,
            "frame {index} has no time in its first column"
        );
    }
    // The spans of the two slow frames are still there, whole.
    assert_eq!(slow.len(), 2);
    for span in &slow {
        let inside = spans_of(&text)
            .into_iter()
            .filter(|inner| {
                inner.depth == 1 && inner.start >= span.start && inner.end() <= span.end()
            })
            .count();
        assert_eq!(inside, 3);
    }
    assert!(spans_of(&text).len() <= 40);
    assert!(kept.len() < 20);
    assert_eq!(
        header_value(&text, "frames without spans"),
        (20 - kept.len()).to_string()
    );
    // The totals still count every frame.
    let summary = section(&text, "# summary");
    assert!(summary[0].starts_with("frame - 20 "), "{}", summary[0]);
    assert!(
        summary[1].starts_with("  budget.frame t_budget 20 "),
        "{}",
        summary[1]
    );
}

#[test]
fn a_frame_with_an_open_scope_on_any_thread_is_not_dropped() {
    crate::group!(OPEN, "t_open");
    let frame = || {
        crate::frame!();
        crate::scope!(OPEN, "open.frame");
        for _ in 0..3 {
            crate::scope!(OPEN, "open.part");
        }
    };
    let session = crate::start(SessionConfig {
        span_budget: 8,
        ..only(&["t_open"])
    });
    frame();
    frame();
    crate::frame!();
    let (ready, is_ready) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        crate::scope!(OPEN, "open.held");
        ready.send(()).unwrap();
        released.recv_timeout(BOUND).unwrap();
    });
    is_ready.recv_timeout(BOUND).unwrap();
    for _ in 3..20 {
        frame();
    }
    let text = session.finish().unwrap();
    release.send(()).unwrap();
    holder.join().unwrap();
    // Frames 0 and 1 ended before the held scope opened, so only they could be dropped. Frame 2
    // has no scope of its own.
    assert_eq!(header_value(&text, "frames without spans"), "2");
    assert_eq!(named(&text, "open.frame").len(), 17);
    assert_eq!(named(&text, "open.part").len(), 51);
    assert!(named(&text, "open.held").is_empty());
    assert_eq!(frame_rows(&text).len(), 20);
}

#[test]
fn a_profile_written_while_the_session_runs_leaves_the_session_whole() {
    crate::group!(NOW, "t_now");
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("temp")
        .join("prof-tests")
        .join("now")
        .join("profile.txt");
    let session = crate::start(SessionConfig {
        output: Some(file.clone()),
        ..only(&["t_now"])
    });
    crate::frame!();
    {
        crate::scope!(NOW, "now.first");
    }
    crate::write_now();
    let early = std::fs::read_to_string(&file).unwrap();
    crate::frame!();
    {
        crate::scope!(NOW, "now.second");
    }
    let text = session.finish().unwrap();
    assert_eq!(named(&early, "now.first").len(), 1);
    assert!(named(&early, "now.second").is_empty());
    assert_eq!(header_value(&early, "frames"), "1");
    assert_eq!(named(&text, "now.first").len(), 1);
    assert_eq!(named(&text, "now.second").len(), 1);
    assert_eq!(header_value(&text, "frames"), "2");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn a_group_is_recorded_only_while_a_session_lists_it() {
    crate::group!(LISTED, "t_listed");
    crate::group!(UNLISTED, "t_unlisted");
    let session = crate::start(only(&["t_listed"]));
    assert!(LISTED.recorded());
    assert!(!UNLISTED.recorded());
    session.finish().unwrap();
    let other = crate::start(only(&["t_unlisted"]));
    assert!(!LISTED.recorded());
    assert!(UNLISTED.recorded());
    other.finish().unwrap();
}

#[test]
fn the_header_states_the_gpu_timing() {
    let session = crate::start(only(&["t_gpu_header"]));
    crate::set_gpu_timing(GpuTiming::Unavailable);
    let text = session.finish().unwrap();
    crate::set_gpu_timing(GpuTiming::No);
    let build = text.lines().nth(1).unwrap();
    assert!(build.ends_with("; gpu timing unavailable"), "{build}");
}

/// A span takes 24 bytes, the size the default span budget's memory is stated from.
#[test]
fn a_span_takes_24_bytes() {
    assert_eq!(std::mem::size_of::<super::Span>(), 24);
}
