// SPDX-License-Identifier: GPL-3.0-only
//! The stand-ins used without the `profile` feature: types with no size and empty functions, so
//! the macros type-check their arguments and leave nothing in the build.

use crate::{GpuTiming, SessionConfig};

/// A timer group. Without the `profile` feature it holds nothing.
#[derive(Debug)]
pub struct Group;

impl Group {
    /// A group named `name`, which starts with `NAME_TAG`: the `group!` macro builds it. A static
    /// given any other name does not compile.
    #[inline(always)]
    pub const fn new(name: &'static str) -> Group {
        assert!(
            crate::is_tagged(name),
            "a group is declared with the group macro"
        );
        Group
    }

    /// Whether the running session records this group. Without the `profile` feature nothing
    /// is recorded.
    #[inline(always)]
    pub fn recorded(&self) -> bool {
        false
    }
}

/// The place in the source of one scope. Without the `profile` feature it holds nothing.
#[derive(Debug)]
pub struct Site;

impl Site {
    /// A site named `name`, which starts with `NAME_TAG`: the `site!` and `scope!` macros build it.
    /// A static given any other name does not compile.
    #[inline(always)]
    pub const fn new(name: &'static str) -> Site {
        assert!(
            crate::is_tagged(name),
            "a site is declared with the site or scope macro"
        );
        Site
    }
}

/// The guard of one running scope. Without the `profile` feature it holds nothing and dropping it
/// does nothing.
#[derive(Debug)]
pub struct ScopeGuard;

impl ScopeGuard {
    /// Opens a scope in `group` whose name is known only at run time. `name` is not asked for.
    #[inline(always)]
    pub fn enter_named<S: AsRef<str>>(
        _group: &'static Group,
        _name: impl FnOnce() -> S,
    ) -> ScopeGuard {
        ScopeGuard
    }

    /// Opens a scope of `site` in `group`.
    #[inline(always)]
    pub fn enter(_group: &'static Group, _site: &'static Site) -> ScopeGuard {
        ScopeGuard
    }
}

/// A recording session. Without the `profile` feature it holds nothing.
#[derive(Debug)]
pub struct Session;

impl Session {
    /// Ends the session. Without the `profile` feature there is no profile to return.
    #[inline(always)]
    pub fn finish(self) -> Option<String> {
        None
    }
}

/// Starts a session with `config`. Without the `profile` feature nothing is recorded.
#[inline(always)]
#[must_use = "the session ends when this value is dropped"]
pub fn start(_config: SessionConfig) -> Session {
    Session
}

/// Starts a session configured by the environment. Without the `profile` feature the environment
/// is not read and nothing is recorded.
#[inline(always)]
#[must_use = "the session ends when this value is dropped"]
pub fn start_from_env() -> Session {
    Session
}

/// Writes the running session's profile to its file without ending the session. Without the
/// `profile` feature it does nothing.
#[inline(always)]
pub fn write_now() {}

/// The error of the last attempt to write a profile file, if it failed. Without the `profile`
/// feature no file is written, so there is none.
#[inline(always)]
pub fn last_write_error() -> Option<String> {
    None
}

/// Marks the start of a frame on the calling thread. Without the `profile` feature it does
/// nothing.
#[inline(always)]
pub fn mark_frame() {}

/// The time on the recorder's clock, nanoseconds. Without the `profile` feature there is no clock
/// and the value is 0.
#[inline(always)]
pub fn now_ns() -> u64 {
    0
}

/// Sets what the header of a profile states about GPU timing. Without the `profile` feature it
/// does nothing.
#[inline(always)]
pub fn set_gpu_timing(_state: GpuTiming) {}

/// Records a span measured elsewhere (on the GPU, for one) on the track named `track`. Without
/// the `profile` feature it does nothing.
#[inline(always)]
pub fn record_track_span(
    _track: &'static str,
    _group: &'static Group,
    _site: &'static Site,
    _depth: u16,
    _start_ns: u64,
    _len_ns: u64,
) {
}

#[cfg(test)]
mod tests;
