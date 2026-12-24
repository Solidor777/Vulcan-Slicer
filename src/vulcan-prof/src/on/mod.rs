// SPDX-License-Identifier: GPL-3.0-only
//! The recorder used with the `profile` feature: groups, scope sites, the scope guard, one span
//! buffer per thread, frame marks, and the session that gathers them.
//!
//! Hidden coupling: a scope is recorded only while a session runs, and a session is identified by
//! its generation number. Groups and sites cache what they resolved for one generation, and a
//! span is kept only when its guard's generation is still the running one, so nothing recorded
//! for one session reaches the next.

mod aggregate;
mod fold;
mod live;
mod write;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::time::Instant;

use self::aggregate::Aggregator;
use self::fold::{Piece, Split, remove};
pub use self::live::{LiveFrame, LiveProfile, LiveScope, live};
use self::write::Header;
use crate::{GpuTiming, SessionConfig};

/// The environment variable that lists the groups to record, comma-separated. Unset, empty or
/// `all` records every group.
const GROUPS_VARIABLE: &str = "VULCAN_PROFILE";

/// The environment variable that names the profile file.
const OUTPUT_VARIABLE: &str = "VULCAN_PROFILE_OUT";

/// The profile file used when `OUTPUT_VARIABLE` is unset, relative to the current directory.
const DEFAULT_OUTPUT: [&str; 3] = ["debug", "dumps", "profile.txt"];

/// How many scopes the measurement of the cost of one scope times.
const COST_SAMPLES: u32 = 20_000;

// The group of the scopes that the cost measurement times.
crate::group!(COST_GROUP, "prof");

/// The site of the scopes that the cost measurement times.
static COST_SITE: Site = crate::site!("scope_cost");

/// The generation of the running session; 0 while none runs. A scope reads this first, so a
/// build that is not recording pays one atomic read per scope.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// The last generation handed out.
static LAST_GENERATION: AtomicU32 = AtomicU32::new(0);

/// What the header of a profile states about GPU timing: 0 for no, 1 for yes, 2 for unavailable.
/// It is a fact of the process's GPU device, so it outlives a session.
static GPU_TIMING: AtomicU8 = AtomicU8::new(0);

/// The instant every time of the recorder is measured from.
static EPOCH: OnceLock<Instant> = OnceLock::new();

/// Whether a session runs. A second `start` waits on `FREED` until it is false.
static BUSY: Mutex<bool> = Mutex::new(false);

/// Signalled when a session ends.
static FREED: Condvar = Condvar::new();

/// What the running session has gathered apart from the thread buffers.
static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The span buffer of every thread that has opened a scope and may still hold spans.
static THREADS: Mutex<Vec<Arc<ThreadShared>>> = Mutex::new(Vec::new());

/// The error of the last attempt to write a profile file.
static WRITE_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// `name` without `NAME_TAG` in front. Panics when `name` does not start with the tag, which for
/// a static is a compile error.
const fn untagged(name: &'static str) -> &'static str {
    assert!(
        crate::is_tagged(name),
        "a name is built by the timer macros"
    );
    name.split_at(crate::NAME_TAG.len()).1
}

/// Locks `mutex`. A lock poisoned by a panic elsewhere is still taken: the recorder's data stays
/// usable after a panic, which is when the panic hook writes the profile.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One timed scope: its name id, its nesting depth on its thread, and its start and length in
/// nanoseconds on the recorder's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    /// The id of the scope's name in the session's name table.
    pub(crate) name: u32,
    /// How many recorded scopes were open on the thread when this one opened.
    pub(crate) depth: u16,
    /// When the scope opened, nanoseconds.
    pub(crate) start_ns: u64,
    /// How long the scope ran, nanoseconds.
    pub(crate) len_ns: u64,
}

/// The spans of one thread, or of one named track such as the GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Track {
    /// The thread's or track's name.
    pub(crate) name: String,
    /// Its spans, sorted by start and then by depth.
    pub(crate) spans: Vec<Span>,
}

/// The names and the kept spans of a session, ready to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dump {
    /// The group and scope name of every name id.
    pub(crate) names: Vec<(String, String)>,
    /// The tracks. When the session has frames, the thread that marked them is first.
    pub(crate) tracks: Vec<Track>,
    /// When the session started, nanoseconds.
    pub(crate) started_ns: u64,
}

/// A timer group: a name, and whether the running session records it.
#[derive(Debug)]
pub struct Group {
    /// The group's name.
    name: &'static str,
    /// The generation this was resolved for, shifted left by one, with the low bit set when that
    /// session records the group.
    cached: AtomicU32,
}

impl Group {
    /// A group named `name` without the `NAME_TAG` it starts with: the `group!` macro builds the
    /// tagged name. A static given any other name does not compile.
    pub const fn new(name: &'static str) -> Group {
        Group {
            name: untagged(name),
            cached: AtomicU32::new(0),
        }
    }

    /// Whether the running session records this group. False when no session runs.
    pub fn recorded(&self) -> bool {
        let generation = GENERATION.load(Ordering::Relaxed);
        generation != 0 && self.is_on(generation)
    }

    /// Whether the session of `generation` records this group. The first call in a session asks
    /// the session and notes the group as seen; later calls read the cached answer.
    fn is_on(&self, generation: u32) -> bool {
        let cached = self.cached.load(Ordering::Relaxed);
        if cached >> 1 == generation {
            return cached & 1 == 1;
        }
        let mut state = lock(&STATE);
        let Some(state) = state.as_mut().filter(|s| s.generation == generation) else {
            return false;
        };
        let on = state.wants(self.name);
        state.seen.insert(self.name);
        self.cached
            .store(generation << 1 | u32::from(on), Ordering::Relaxed);
        on
    }
}

/// The sites of the scopes named at run time, by group and name. Each is made once and lives as
/// long as the process, as a declared site does.
static NAMED: Mutex<BTreeMap<&str, BTreeMap<&str, &Site>>> = Mutex::new(BTreeMap::new());

/// The site of the scope `name` in `group`.
fn named_site(group: &'static str, name: &str) -> &'static Site {
    let mut named = lock(&NAMED);
    let sites = named.entry(group).or_default();
    if let Some(site) = sites.get(name) {
        return site;
    }
    let name: &'static str = Box::leak(name.into());
    let site: &'static Site = Box::leak(Box::new(Site {
        name,
        cached: AtomicU64::new(0),
    }));
    sites.insert(name, site);
    site
}

/// The place in the source of one scope: its name, and its id in the running session's name
/// table.
#[derive(Debug)]
pub struct Site {
    /// The scope's name.
    name: &'static str,
    /// The generation the id was given in, in the high 32 bits, and the id in the low 32.
    cached: AtomicU64,
}

impl Site {
    /// A site named `name` without the `NAME_TAG` it starts with: the `site!` and `scope!` macros
    /// build the tagged name. A static given any other name does not compile.
    pub const fn new(name: &'static str) -> Site {
        Site {
            name: untagged(name),
            cached: AtomicU64::new(0),
        }
    }

    /// The id of this site's name in the session of `generation`, or `None` when that session has
    /// ended.
    fn id(&self, group: &Group, generation: u32) -> Option<u32> {
        let cached = self.cached.load(Ordering::Relaxed);
        if (cached >> 32) as u32 == generation {
            return Some(cached as u32);
        }
        let mut state = lock(&STATE);
        let state = state.as_mut().filter(|s| s.generation == generation)?;
        let id = state.intern(group.name, self.name);
        self.cached.store(
            u64::from(generation) << 32 | u64::from(id),
            Ordering::Relaxed,
        );
        Some(id)
    }
}

/// The part of a thread's recorder state that other threads read.
#[derive(Debug)]
struct ThreadShared {
    /// The thread's name with white space replaced, or `thread-N` for an unnamed thread.
    name: String,
    /// When the scope open at depth 0 on this thread opened, nanoseconds: `u64::MAX` when none
    /// is open, and 0 while one is opening and its start is not read yet. The frame thread reads
    /// this to tell which frames can gain no more spans, so the 0 is stored before the clock is
    /// read and `u64::MAX` after the span is in the buffer.
    oldest_open_ns: AtomicU64,
    /// The spans of scopes that have closed, in closing order.
    spans: Mutex<Vec<Span>>,
}

/// A thread's recorder state.
struct Local {
    /// The part other threads read. `THREADS` holds a second reference, so the spans outlive the
    /// thread.
    shared: Arc<ThreadShared>,
    /// How many recorded scopes are open on this thread.
    depth: Cell<u16>,
}

impl Local {
    /// The state of the calling thread, entered in `THREADS`.
    fn register() -> Local {
        let mut threads = lock(&THREADS);
        let name = match std::thread::current().name() {
            Some(name) => write::field(name),
            None => format!("thread-{}", threads.len()),
        };
        let shared = Arc::new(ThreadShared {
            name,
            oldest_open_ns: AtomicU64::new(u64::MAX),
            spans: Mutex::new(Vec::new()),
        });
        threads.push(Arc::clone(&shared));
        Local {
            shared,
            depth: Cell::new(0),
        }
    }
}

thread_local! {
    /// The calling thread's recorder state, made on its first recorded scope or frame mark.
    static LOCAL: Local = Local::register();
}

/// Where the spans of a gathered track came from.
enum Source {
    /// A thread's buffer.
    Thread(Arc<ThreadShared>),
    /// The named track of this index in `State::tracks`.
    Named(usize),
}

/// What the running session has gathered apart from the thread buffers.
struct State {
    /// The session's generation.
    generation: u32,
    /// The session's configuration.
    config: SessionConfig,
    /// When the session started, nanoseconds.
    started_ns: u64,
    /// The measured cost of one recorded scope, nanoseconds.
    scope_cost_ns: u64,
    /// The group and scope name of every name id.
    names: Vec<(&'static str, &'static str)>,
    /// The id of every group and scope name pair.
    ids: HashMap<(&'static str, &'static str), u32>,
    /// The groups a scope has asked about.
    seen: BTreeSet<&'static str>,
    /// The start of every frame, nanoseconds.
    frames: Vec<u64>,
    /// For every frame, whether its spans were folded and dropped to stay inside the budget.
    dropped: Vec<bool>,
    /// The frames folded so far: the dropped ones.
    aggregator: Aggregator,
    /// The thread that marked the first frame.
    frame_thread: Option<Arc<ThreadShared>>,
    /// The spans recorded on named tracks, by track name, in first-use order.
    tracks: Vec<(&'static str, Vec<Span>)>,
}

impl State {
    /// The state of a session that starts now.
    fn new(generation: u32, config: SessionConfig, scope_cost_ns: u64) -> State {
        State {
            generation,
            config,
            started_ns: now_ns(),
            scope_cost_ns,
            names: Vec::new(),
            ids: HashMap::new(),
            seen: BTreeSet::new(),
            frames: Vec::new(),
            dropped: Vec::new(),
            aggregator: Aggregator::new(),
            frame_thread: None,
            tracks: Vec::new(),
        }
    }

    /// Whether the session records the group named `name`.
    fn wants(&self, name: &str) -> bool {
        match &self.config.groups {
            Some(groups) => groups.iter().any(|group| group == name),
            None => true,
        }
    }

    /// The id of the pair of `group` and `name`, given on first use.
    fn intern(&mut self, group: &'static str, name: &'static str) -> u32 {
        if let Some(id) = self.ids.get(&(group, name)) {
            return *id;
        }
        let id = self.names.len() as u32;
        self.names.push((group, name));
        self.ids.insert((group, name), id);
        id
    }

    /// How many spans the session holds in the thread buffers and the named tracks.
    fn buffered(&self) -> usize {
        let threads: usize = lock(&THREADS)
            .iter()
            .map(|thread| lock(&thread.spans).len())
            .sum();
        threads
            + self
                .tracks
                .iter()
                .map(|(_, spans)| spans.len())
                .sum::<usize>()
    }

    /// The spans recorded so far as tracks, each sorted by start and then depth, and where each
    /// track came from. When the session has frames, the frame thread is first. With `take` the
    /// thread buffers are emptied; without it they are copied.
    fn gather(&self, take: bool) -> (Vec<Track>, Vec<Source>) {
        let mut tracks = Vec::new();
        let mut sources = Vec::new();
        for thread in lock(&THREADS).iter() {
            let marks_frames = self
                .frame_thread
                .as_ref()
                .is_some_and(|marker| Arc::ptr_eq(marker, thread));
            let spans = {
                let mut buffer = lock(&thread.spans);
                if take {
                    std::mem::take(&mut *buffer)
                } else {
                    buffer.clone()
                }
            };
            if !marks_frames && spans.is_empty() {
                continue;
            }
            let at = if marks_frames { 0 } else { tracks.len() };
            tracks.insert(
                at,
                Track {
                    name: thread.name.clone(),
                    spans,
                },
            );
            sources.insert(at, Source::Thread(Arc::clone(thread)));
        }
        for (index, (name, spans)) in self.tracks.iter().enumerate() {
            tracks.push(Track {
                name: (*name).to_owned(),
                spans: spans.clone(),
            });
            sources.push(Source::Named(index));
        }
        for track in &mut tracks {
            track.spans.sort_by_key(|span| (span.start_ns, span.depth));
        }
        (tracks, sources)
    }

    /// Folds the fastest frames that can gain no more spans and removes their spans, until the
    /// session holds at most half its span budget. A frame can gain no more spans when it ended
    /// before every thread's open top-level scope started.
    fn trim(&mut self) {
        // Read before the buffers are taken: a top-level scope that closes in between is then
        // still counted as open, and its frame is kept.
        let limit = lock(&THREADS)
            .iter()
            .map(|thread| thread.oldest_open_ns.load(Ordering::SeqCst))
            .min()
            .unwrap_or(u64::MAX);
        let (mut tracks, sources) = self.gather(true);
        let mut left: usize = tracks.iter().map(|track| track.spans.len()).sum();
        let split = Split::new(&tracks, &self.frames, self.frame_thread.is_some());
        let mut candidates: Vec<usize> = (0..self.frames.len().saturating_sub(1))
            .filter(|index| !self.dropped[*index] && self.frames[index + 1] <= limit)
            .collect();
        candidates.sort_by_key(|index| (split.work_ns(*index), *index));
        let mut gone: Vec<Piece> = Vec::new();
        for index in candidates {
            if left <= self.config.span_budget / 2 {
                break;
            }
            split.fold_frame(&mut self.aggregator, index, self.frames[index + 1]);
            self.dropped[index] = true;
            left -= split.len(index);
            gone.extend(split.pieces(index).iter().cloned());
        }
        remove(&mut tracks, gone);
        for (track, source) in tracks.into_iter().zip(sources) {
            match source {
                Source::Thread(thread) => {
                    let mut buffer = lock(&thread.spans);
                    let newer = std::mem::replace(&mut *buffer, track.spans);
                    buffer.extend(newer);
                }
                Source::Named(index) => self.tracks[index].1 = track.spans,
            }
        }
    }

    /// What the header states about the session.
    fn header(&self) -> Header {
        Header {
            release: !cfg!(debug_assertions),
            groups: self.config.groups.clone(),
            scope_cost_ns: self.scope_cost_ns,
            gpu_timing: match GPU_TIMING.load(Ordering::Relaxed) {
                1 => "yes",
                2 => "unavailable",
                _ => "no",
            },
            frames_without_spans: self.dropped.iter().filter(|dropped| **dropped).count(),
            groups_not_seen: self
                .config
                .groups
                .iter()
                .flatten()
                .filter(|group| !self.seen.contains(group.as_str()))
                .cloned()
                .collect(),
        }
    }

    /// The profile of the session as it stands, as text. The session goes on unchanged.
    fn snapshot(&self) -> String {
        let (tracks, _) = self.gather(false);
        self.report(self.aggregator.clone(), tracks)
    }

    /// The profile as text, from `tracks` (as `gather` returns them) and the frames folded so
    /// far in `aggregator`. Scopes still open are left out with everything inside them.
    fn report(&self, mut aggregator: Aggregator, mut tracks: Vec<Track>) -> String {
        let ended_ns = now_ns();
        let frame_track = self.frame_thread.is_some();
        let split = Split::new(&tracks, &self.frames, frame_track);
        let mut gone: Vec<Piece> = split.orphans().to_vec();
        for index in 0..self.frames.len() {
            if self.dropped[index] {
                // Spans that reached a dropped frame after it was folded: GPU times arrive some
                // frames late.
                split.fold_late(&mut aggregator, index);
                gone.extend(split.pieces(index).iter().cloned());
            } else {
                let next_ns = self.frames.get(index + 1).copied().unwrap_or(ended_ns);
                split.fold_frame(&mut aggregator, index, next_ns);
            }
        }
        split.fold_unframed(&mut aggregator);
        remove(&mut tracks, gone);
        let mut at = 0;
        tracks.retain(|track| {
            at += 1;
            (frame_track && at == 1) || !track.spans.is_empty()
        });
        let dump = Dump {
            names: self
                .names
                .iter()
                .map(|(group, name)| ((*group).to_owned(), (*name).to_owned()))
                .collect(),
            tracks,
            started_ns: self.started_ns,
        };
        write::render(&dump, &aggregator.finish(self.frames.len()), &self.header())
    }
}

/// The scope a guard has open.
#[derive(Debug)]
struct Open {
    /// The generation of the session the scope opened in.
    generation: u32,
    /// The id of the scope's name.
    name: u32,
    /// The scope's depth on its thread.
    depth: u16,
    /// When the scope opened, nanoseconds.
    start_ns: u64,
}

/// The guard of one running scope: the scope is recorded when the guard drops.
#[derive(Debug)]
pub struct ScopeGuard {
    /// The open scope, or `None` when no session runs or the session does not record the group.
    open: Option<Open>,
}

impl ScopeGuard {
    /// Opens a scope in `group` whose name is known only at run time, such as that of a task.
    /// `name` is in lower case with no white space, and is asked for only while the group is
    /// recorded.
    pub fn enter_named<S: AsRef<str>>(
        group: &'static Group,
        name: impl FnOnce() -> S,
    ) -> ScopeGuard {
        if !group.recorded() {
            return ScopeGuard { open: None };
        }
        ScopeGuard::enter(group, named_site(group.name, name().as_ref()))
    }

    /// Opens a scope of `site` in `group`. Nothing is recorded when no session runs or the
    /// running session does not record `group`.
    #[inline]
    pub fn enter(group: &'static Group, site: &'static Site) -> ScopeGuard {
        let generation = GENERATION.load(Ordering::Relaxed);
        if generation == 0 || !group.is_on(generation) {
            return ScopeGuard { open: None };
        }
        let Some(name) = site.id(group, generation) else {
            return ScopeGuard { open: None };
        };
        let Ok((depth, start_ns)) = LOCAL.try_with(|local| {
            let depth = local.depth.get();
            local.depth.set(depth.saturating_add(1));
            let oldest = &local.shared.oldest_open_ns;
            if depth == 0 {
                oldest.store(0, Ordering::SeqCst);
            }
            let start_ns = now_ns();
            if depth == 0 {
                oldest.store(start_ns, Ordering::SeqCst);
            }
            (depth, start_ns)
        }) else {
            return ScopeGuard { open: None };
        };
        ScopeGuard {
            open: Some(Open {
                generation,
                name,
                depth,
                start_ns,
            }),
        }
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        let Some(open) = self.open.take() else {
            return;
        };
        let end_ns = now_ns();
        let _ = LOCAL.try_with(|local| {
            local.depth.set(local.depth.get().saturating_sub(1));
            {
                // The generation is read under the buffer's lock: a session that ends or starts
                // takes or clears the buffer under the same lock after it has changed the
                // generation, so a span of an ended session never reaches the next one.
                let mut spans = lock(&local.shared.spans);
                if GENERATION.load(Ordering::SeqCst) == open.generation {
                    spans.push(Span {
                        name: open.name,
                        depth: open.depth,
                        start_ns: open.start_ns,
                        len_ns: end_ns.saturating_sub(open.start_ns),
                    });
                }
            }
            if open.depth == 0 {
                local
                    .shared
                    .oldest_open_ns
                    .store(u64::MAX, Ordering::SeqCst);
            }
        });
    }
}

/// A recording session. Scopes are recorded from `start` until the session finishes or drops.
#[derive(Debug)]
pub struct Session {
    /// The session's generation.
    generation: u32,
}

impl Session {
    /// Ends the session and returns its profile as text. When the configuration names a file the
    /// text is also written there; a failure to write is kept for `last_write_error`.
    ///
    /// Scopes still open on any thread are left out.
    pub fn finish(self) -> Option<String> {
        self.end()
    }

    /// Ends the session when it still runs and returns its profile.
    fn end(&self) -> Option<String> {
        if GENERATION
            .compare_exchange(self.generation, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return None;
        }
        let mut state = lock(&STATE).take()?;
        let aggregator = std::mem::replace(&mut state.aggregator, Aggregator::new());
        let (tracks, _) = state.gather(true);
        let text = state.report(aggregator, tracks);
        store(&state.config, &text);
        *lock(&BUSY) = false;
        FREED.notify_one();
        Some(text)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.end();
    }
}

/// Writes `text` to the file `config` names, making its folder, and keeps a failure for
/// `last_write_error`.
fn store(config: &SessionConfig, text: &str) {
    let Some(path) = &config.output else {
        return;
    };
    *lock(&WRITE_ERROR) = write_file(path, text)
        .err()
        .map(|error| format!("{}: {error}", path.display()));
}

/// Writes `text` to the file at `path`, making its folder.
fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, text)
}

/// Writes the profile of the running session, as it stands, to the file at `path`, making its
/// folder. The session goes on. It fails when no session runs or the file cannot be written.
pub fn save(path: &Path) -> std::io::Result<()> {
    let text = lock(&STATE).as_ref().map(State::snapshot);
    let text = text.ok_or_else(|| std::io::Error::other("no profile is being recorded"))?;
    write_file(path, &text)
}

/// Starts a session with `config`. Only one session runs in a process: a second call waits until
/// the running session has ended.
#[must_use = "the session ends when this value is dropped"]
pub fn start(config: SessionConfig) -> Session {
    let mut busy = lock(&BUSY);
    while *busy {
        busy = FREED.wait(busy).unwrap_or_else(PoisonError::into_inner);
    }
    *busy = true;
    drop(busy);
    lock(&THREADS).retain(|thread| Arc::strong_count(thread) > 1);
    clear_buffers();
    *lock(&WRITE_ERROR) = None;
    let scope_cost_ns = measure_scope_cost();
    let generation = next_generation();
    *lock(&STATE) = Some(State::new(generation, config, scope_cost_ns));
    GENERATION.store(generation, Ordering::SeqCst);
    Session { generation }
}

/// A generation no session has had.
fn next_generation() -> u32 {
    LAST_GENERATION.fetch_add(1, Ordering::Relaxed) + 1
}

/// Empties every thread's span buffer.
fn clear_buffers() {
    for thread in lock(&THREADS).iter() {
        lock(&thread.spans).clear();
    }
}

/// The mean cost of one recorded scope, nanoseconds: `COST_SAMPLES` scopes are timed in a
/// session of their own, which is then thrown away.
fn measure_scope_cost() -> u64 {
    let generation = next_generation();
    *lock(&STATE) = Some(State::new(generation, SessionConfig::default(), 0));
    GENERATION.store(generation, Ordering::SeqCst);
    let started_ns = now_ns();
    for _ in 0..COST_SAMPLES {
        drop(ScopeGuard::enter(&COST_GROUP, &COST_SITE));
    }
    let cost_ns = now_ns().saturating_sub(started_ns) / u64::from(COST_SAMPLES);
    GENERATION.store(0, Ordering::SeqCst);
    *lock(&STATE) = None;
    clear_buffers();
    cost_ns
}

/// Starts a session configured by the environment: `VULCAN_PROFILE` lists the groups to
/// record, comma-separated (unset, empty or `all` records every group), and
/// `VULCAN_PROFILE_OUT` names the file (unset, `debug/dumps/profile.txt` under the current
/// directory).
#[must_use = "the session ends when this value is dropped"]
pub fn start_from_env() -> Session {
    let groups = std::env::var(GROUPS_VARIABLE).ok().and_then(|list| {
        let names: Vec<String> = list
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        let all = names.is_empty() || names.iter().any(|name| name == "all");
        (!all).then_some(names)
    });
    let output = match std::env::var_os(OUTPUT_VARIABLE) {
        Some(path) if !path.is_empty() => path.into(),
        _ => DEFAULT_OUTPUT.iter().collect(),
    };
    start(SessionConfig {
        groups,
        output: Some(output),
        ..SessionConfig::default()
    })
}

/// Writes the running session's profile to its file without ending the session. It does nothing
/// when no session runs, the session names no file, or the recorder's state is locked at that
/// moment: by the calling thread's own interrupted work (a panic inside the recorder), or by
/// another thread that is marking a frame or ending the session.
pub fn write_now() {
    let state = match STATE.try_lock() {
        Ok(state) => state,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    if let Some(state) = state.as_ref().filter(|state| state.config.output.is_some()) {
        store(&state.config, &state.snapshot());
    }
}

/// The error of the last attempt to write a profile file since the last session started, if that
/// attempt failed.
pub fn last_write_error() -> Option<String> {
    lock(&WRITE_ERROR).clone()
}

/// Marks the start of a frame on the calling thread. The frame runs to the next mark. The thread
/// that marks the first frame of a session is the session's frame thread; a mark from any other
/// thread starts a frame too, so one thread marks every frame.
///
/// When the session holds more spans than its budget, the spans of the fastest finished frames are
/// dropped here; those frames keep their totals.
pub fn mark_frame() {
    let generation = GENERATION.load(Ordering::Relaxed);
    if generation == 0 {
        return;
    }
    let mut state = lock(&STATE);
    let Some(state) = state.as_mut().filter(|s| s.generation == generation) else {
        return;
    };
    if state.frame_thread.is_none() {
        state.frame_thread = LOCAL.try_with(|local| Arc::clone(&local.shared)).ok();
    }
    // A trim moves spans, so it waits for a mark at which no read is under way; this thread does
    // not wait for the read.
    if state.buffered() > state.config.span_budget
        && !matches!(live::READING.try_lock(), Err(TryLockError::WouldBlock))
    {
        state.trim();
    }
    // Read after the trim, so the time it takes falls in the wait of the frame before.
    state.frames.push(now_ns());
    state.dropped.push(false);
}

/// The time on the recorder's clock: nanoseconds since the clock's first use in the process.
#[inline]
pub fn now_ns() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// Sets what the header of a profile states about GPU timing. The value is kept for every later
/// session of the process.
pub fn set_gpu_timing(state: GpuTiming) {
    let code = match state {
        GpuTiming::No => 0,
        GpuTiming::Yes => 1,
        GpuTiming::Unavailable => 2,
    };
    GPU_TIMING.store(code, Ordering::Relaxed);
}

/// Records a span measured elsewhere (on the GPU, for one) on the track named `track`:
/// `start_ns` on the recorder's clock, `len_ns` long, at `depth` on that track. A length that runs
/// past the end of the clock is cut there. Nothing is recorded when no session runs or the
/// running session does not record `group`.
pub fn record_track_span(
    track: &'static str,
    group: &'static Group,
    site: &'static Site,
    depth: u16,
    start_ns: u64,
    len_ns: u64,
) {
    let generation = GENERATION.load(Ordering::Relaxed);
    if generation == 0 || !group.is_on(generation) {
        return;
    }
    let Some(name) = site.id(group, generation) else {
        return;
    };
    let mut state = lock(&STATE);
    let Some(state) = state.as_mut().filter(|s| s.generation == generation) else {
        return;
    };
    let span = Span {
        name,
        depth,
        start_ns,
        len_ns: len_ns.min(u64::MAX - start_ns),
    };
    match state.tracks.iter_mut().find(|(name, _)| *name == track) {
        Some((_, spans)) => spans.push(span),
        None => state.tracks.push((track, vec![span])),
    }
}

#[cfg(test)]
mod tests;
