// SPDX-License-Identifier: AGPL-3.0-only
//! What the running session holds of the latest frames, for display while it runs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::{STATE, Span, State, THREADS, ThreadShared, lock};

/// The most finished frames a [`LiveProfile`] holds.
const FRAMES: usize = 240;

/// The most scopes a [`LiveProfile`] lists.
const SCOPES: usize = 20;

/// The most spans a read copies while it holds one of the recorder's locks: 96 KiB.
const CHUNK: usize = 4096;

/// Held while the running session is read. No spans are dropped to stay inside the budget while
/// it is held, so a span keeps its place in its buffer for the whole read.
pub(super) static READING: Mutex<()> = Mutex::new(());

/// One finished frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LiveFrame {
    /// From the frame's start to the end of its last top-level scope on the frame thread,
    /// nanoseconds.
    pub work_ns: u64,
    /// The rest of the time up to the next frame, nanoseconds.
    pub wait_ns: u64,
}

/// One scope over the latest frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveScope {
    /// The scope's group.
    pub group: &'static str,
    /// The scope's name.
    pub name: &'static str,
    /// How many times it ran.
    pub calls: u64,
    /// The sum of its runs, nanoseconds.
    pub total_ns: u64,
    /// Its longest run, nanoseconds.
    pub max_ns: u64,
}

/// The latest frames of the running session and the scopes that ran in them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveProfile {
    /// Whether a session runs. The other fields are empty while none does.
    pub recording: bool,
    /// The latest finished frames, oldest first.
    pub frames: Vec<LiveFrame>,
    /// The scopes that closed since the oldest of those frames started (since the session
    /// started when no frame has finished), the one with the longest run first.
    pub slowest: Vec<LiveScope>,
}

/// Reads the running session. It looks at every kept span, so a display reads it a few times a
/// second, not more. It holds a lock of the recorder only to copy a bounded piece of what it
/// reads, so a thread that records does not wait for the whole read.
pub fn live() -> LiveProfile {
    let _reading = lock(&READING);
    Read::start().and_then(Read::finish).unwrap_or_default()
}

/// The calls of one name id and their times, nanoseconds.
#[derive(Default)]
struct Times {
    calls: u64,
    total_ns: u64,
    max_ns: u64,
}

/// A read under way: what it copied of the session when it started and what it has counted.
struct Read {
    /// The generation of the session being read.
    generation: u32,
    /// The starts of the oldest frame read and of every later one, nanoseconds.
    starts: Vec<u64>,
    /// The work time of each finished frame read whose spans were dropped, nanoseconds.
    dropped_work: Vec<Option<u64>>,
    /// Spans that closed before this are not counted, nanoseconds.
    since_ns: u64,
    /// The end of the last top-level span of each finished frame, on the frame thread.
    ends: Vec<u64>,
    /// The counts by name id.
    scopes: HashMap<u32, Times>,
    /// The thread that marks the frames.
    frame_thread: Option<Arc<ThreadShared>>,
}

impl Read {
    /// A read of the running session, or `None` when none runs.
    fn start() -> Option<Read> {
        let state = lock(&STATE);
        let state: &State = state.as_ref()?;
        let finished = state.frames.len().saturating_sub(1);
        let first = finished.saturating_sub(FRAMES);
        // A frame whose spans were dropped to stay inside the budget keeps its totals.
        let dropped_work = (first..finished)
            .map(|index| {
                let row = state.aggregator.row(index).filter(|_| state.dropped[index]);
                row.map(|row| row.work_ns)
            })
            .collect();
        Some(Read {
            generation: state.generation,
            starts: state.frames[first..].to_vec(),
            dropped_work,
            since_ns: if finished == 0 {
                state.started_ns
            } else {
                state.frames[first]
            },
            ends: vec![0; finished - first],
            scopes: HashMap::new(),
            frame_thread: state.frame_thread.clone(),
        })
    }

    /// Counts `spans`; those of the frame thread also set where the frames' work ends.
    fn add(&mut self, spans: &[Span], marks_frames: bool) {
        for span in spans {
            let end_ns = span.start_ns.saturating_add(span.len_ns);
            if end_ns < self.since_ns {
                continue;
            }
            let times = self.scopes.entry(span.name).or_default();
            times.calls += 1;
            times.total_ns = times.total_ns.saturating_add(span.len_ns);
            times.max_ns = times.max_ns.max(span.len_ns);
            if marks_frames && span.depth == 0 {
                let after = self.starts.partition_point(|start| *start <= span.start_ns);
                if let Some(end) = after.checked_sub(1).and_then(|at| self.ends.get_mut(at)) {
                    *end = (*end).max(end_ns);
                }
            }
        }
    }

    /// Counts the spans of every thread and named track and returns the profile, or `None` when
    /// the session has ended meanwhile.
    fn finish(mut self) -> Option<LiveProfile> {
        let mut chunk = Vec::with_capacity(CHUNK);
        let threads = lock(&THREADS).clone();
        for thread in threads {
            let marks_frames = self
                .frame_thread
                .as_ref()
                .is_some_and(|marker| Arc::ptr_eq(marker, &thread));
            let mut at = 0;
            loop {
                copy_chunk(&mut chunk, &lock(&thread.spans), at);
                self.add(&chunk, marks_frames);
                at += chunk.len();
                // A short piece is the end, also of a buffer that is still growing.
                if chunk.len() < CHUNK {
                    break;
                }
            }
        }
        let mut track = 0;
        let mut at = 0;
        loop {
            {
                let state = lock(&STATE);
                let state = state.as_ref().filter(|s| s.generation == self.generation)?;
                let Some((name, spans)) = state.tracks.get(track) else {
                    break;
                };
                if *name == crate::WAIT_TRACK {
                    chunk.clear();
                } else {
                    copy_chunk(&mut chunk, spans, at);
                }
            }
            self.add(&chunk, false);
            at += chunk.len();
            if chunk.len() < CHUNK {
                track += 1;
                at = 0;
            }
        }
        self.profile()
    }

    /// The profile of what has been counted, or `None` when the session has ended.
    fn profile(self) -> Option<LiveProfile> {
        let frames = self
            .ends
            .into_iter()
            .zip(self.dropped_work)
            .enumerate()
            .map(|(at, (end_ns, dropped_work))| {
                let start_ns = self.starts[at];
                let work_ns = dropped_work.unwrap_or_else(|| end_ns.saturating_sub(start_ns));
                let length_ns = self.starts[at + 1].saturating_sub(start_ns);
                LiveFrame {
                    work_ns,
                    wait_ns: length_ns.saturating_sub(work_ns),
                }
            })
            .collect();
        let mut slowest: Vec<LiveScope> = {
            let state = lock(&STATE);
            let state = state.as_ref().filter(|s| s.generation == self.generation)?;
            self.scopes
                .into_iter()
                .map(|(name, times)| {
                    let (group, name) = state.names[name as usize];
                    LiveScope {
                        group,
                        name,
                        calls: times.calls,
                        total_ns: times.total_ns,
                        max_ns: times.max_ns,
                    }
                })
                .collect()
        };
        slowest.sort_by(|a, b| {
            b.max_ns
                .cmp(&a.max_ns)
                .then_with(|| (a.group, a.name).cmp(&(b.group, b.name)))
        });
        slowest.truncate(SCOPES);
        Some(LiveProfile {
            recording: true,
            frames,
            slowest,
        })
    }
}

/// Fills `chunk` with the spans of `spans` from index `at`, at most `CHUNK` of them.
fn copy_chunk(chunk: &mut Vec<Span>, spans: &[Span], at: usize) {
    chunk.clear();
    let rest = spans.get(at..).unwrap_or_default();
    chunk.extend_from_slice(&rest[..rest.len().min(CHUNK)]);
}
