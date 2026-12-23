// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the stand-ins used without the `profile` feature.

use std::mem::{needs_drop, size_of};

use super::{Group, ScopeGuard, Session, Site};
use crate::{GpuTiming, SessionConfig};

#[test]
fn off_state_types_have_no_size() {
    assert_eq!(size_of::<Group>(), 0);
    assert_eq!(size_of::<Site>(), 0);
    assert_eq!(size_of::<ScopeGuard>(), 0);
    assert_eq!(size_of::<Session>(), 0);
    assert!(!needs_drop::<ScopeGuard>());
    assert!(!needs_drop::<Session>());
}

#[test]
fn off_state_session_returns_nothing() {
    crate::group!(QUIET, "quiet");
    let session = crate::start(SessionConfig::default());
    crate::frame!();
    {
        crate::scope!(QUIET, "outer");
        {
            crate::scope!(QUIET, "inner");
        }
    }
    crate::set_gpu_timing(GpuTiming::Yes);
    assert!(!QUIET.recorded());
    assert_eq!(session.finish(), None);
    assert_eq!(crate::now_ns(), 0);
    assert_eq!(crate::last_write_error(), None);
}
