// SPDX-License-Identifier: GPL-3.0-only
//! Scope timers: named, nested scopes in declared groups, recorded per thread and per frame.
//!
//! The macros [`group!`], [`scope!`] and [`frame!`] are always available. With the `profile`
//! Cargo feature off, which is the default, every type of this crate has no size and every function
//! is empty: a scope does no work and keeps no data, and its name is text nothing reads. Every
//! group and scope name is built by the macros with [`NAME_TAG`] in front, so one search of a
//! binary for the tag shows whether any name is in it. With the feature on, scopes that run
//! inside a recording session are kept as spans, and the session returns them as a text profile
//! when it ends.
//!
//! Times are nanoseconds from the first use of the clock in the process. This crate depends on the
//! standard library only.

use std::path::PathBuf;

#[cfg(not(feature = "profile"))]
mod off;
#[cfg(feature = "profile")]
mod on;

#[cfg(not(feature = "profile"))]
pub use off::{
    Group, ScopeGuard, Session, Site, last_write_error, mark_frame, now_ns, record_track_span,
    set_gpu_timing, start, start_from_env, write_now,
};
#[cfg(feature = "profile")]
pub use on::{
    Group, ScopeGuard, Session, Site, last_write_error, mark_frame, now_ns, record_track_span,
    set_gpu_timing, start, start_from_env, write_now,
};

#[cfg(feature = "profile")]
pub use on::{LiveFrame, LiveProfile, LiveScope, live, save};

#[cfg(test)]
mod tests;

/// The text the macros put in front of every group and scope name. The program's code spells the
/// tag only here and in [`tagged!`], and reads it to check, build or strip a name, so a binary
/// that holds the tag holds a timer name. The recorder writes names without it.
pub const NAME_TAG: &str = "vulcan-timer:";

/// Whether `name` starts with `NAME_TAG`.
const fn is_tagged(name: &str) -> bool {
    let tag = NAME_TAG.as_bytes();
    let bytes = name.as_bytes();
    if bytes.len() < tag.len() {
        return false;
    }
    let mut at = 0;
    while at < tag.len() {
        if bytes[at] != tag[at] {
            return false;
        }
        at += 1;
    }
    true
}

/// Whether this build records: true with the `profile` feature, false without it.
pub const ENABLED: bool = cfg!(feature = "profile");

/// The track of the time that tasks waited in a queue. It is no work, so the slowest scopes of a
/// [`LiveProfile`] leave it out.
pub const WAIT_TRACK: &str = "task waits";

/// The number of the profile file format, written in the file's first line.
pub const FORMAT_VERSION: u32 = 1;

/// The span budget of a session that names none: the most spans kept in memory before the spans
/// of the fastest finished frames are folded into the totals and dropped.
///
/// A span takes 24 bytes, so a full budget is 48 MB.
pub const DEFAULT_SPAN_BUDGET: usize = 2_000_000;

/// Whether GPU time is measured, as the second line of a profile states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuTiming {
    /// Nothing measures GPU time: no window with a GPU device is open.
    No,
    /// GPU scopes are measured.
    Yes,
    /// The GPU device cannot write a timestamp inside a render pass.
    Unavailable,
}

/// What a recording session records and where it writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionConfig {
    /// The names of the groups to record; `None` records every group.
    pub groups: Option<Vec<String>>,
    /// The file the profile is written to when the session ends; `None` writes no file.
    pub output: Option<PathBuf>,
    /// The most spans kept in memory.
    pub span_budget: usize,
}

impl Default for SessionConfig {
    /// Every group, no file, and `DEFAULT_SPAN_BUDGET`.
    fn default() -> SessionConfig {
        SessionConfig {
            groups: None,
            output: None,
            span_budget: DEFAULT_SPAN_BUDGET,
        }
    }
}

/// Declares a timer group: `group!(pub SIM, "sim")` makes a static `SIM` that scopes name.
///
/// A group's name is fixed text in lower case with no white space. A session records a group when
/// its configuration lists the name, or lists no names at all.
#[macro_export]
macro_rules! group {
    ($vis:vis $ident:ident, $name:literal) => {
        #[doc = concat!("The `", $name, "` timer group.")]
        $vis static $ident: $crate::Group = $crate::Group::new($crate::tagged!($name));
    };
}

/// Times the rest of the enclosing block as one span named `$name` in the group `$group`.
///
/// Scopes nest: a scope opened while another is open on the same thread is recorded one level
/// below it. The name is fixed text in lower case with no white space.
#[macro_export]
macro_rules! scope {
    ($group:expr, $name:literal) => {
        let _scope_guard = {
            #[doc = concat!("The `", $name, "` scope.")]
            static SITE: $crate::Site = $crate::site!($name);
            $crate::ScopeGuard::enter(&$group, &SITE)
        };
    };
}

/// The site of a scope named `$name`, for a static that is declared apart from its scope: a
/// span measured elsewhere, or a scope picked at run time from a table. The name is fixed text in
/// lower case with no white space.
#[macro_export]
macro_rules! site {
    ($name:literal) => {
        $crate::Site::new($crate::tagged!($name))
    };
}

/// The name `$name` with `NAME_TAG` in front, as `Group::new` and `Site::new` take it.
#[macro_export]
macro_rules! tagged {
    ($name:literal) => {
        concat!("vulcan-timer:", $name)
    };
}

/// Marks the start of a frame on the calling thread. A frame runs to the next mark.
#[macro_export]
macro_rules! frame {
    () => {
        $crate::mark_frame()
    };
}
