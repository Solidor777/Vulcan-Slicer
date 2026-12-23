// SPDX-License-Identifier: GPL-3.0-only
//! The frame rate cap: how long a frame waits before it starts.

use std::time::{Duration, Instant};

use crate::prefs::FRAME_RATE_CAP_RANGE;

#[cfg(test)]
mod tests;

/// The time from the start of one frame to the start of the next at `cap` frames per second.
/// A cap outside `FRAME_RATE_CAP_RANGE` counts as the nearest end of the range.
pub(crate) fn frame_interval(cap: u32) -> Duration {
    let cap = cap.clamp(*FRAME_RATE_CAP_RANGE.start(), *FRAME_RATE_CAP_RANGE.end());
    Duration::from_secs(1) / cap
}

/// Keeps the starts of frames at least one interval apart on average.
///
/// Each frame has a time it is due. A frame that is ready early waits until then. A frame that is
/// ready late, by less than one interval, starts at once and leaves the times of later frames as
/// they are, so a wait that ran long is made up by a shorter one and the rate over many frames is
/// the cap. A frame that is ready an interval or more late starts the schedule again from its own
/// start, so time the program spent idle or busy is not made up with a burst of frames. So does a
/// frame whose due time is more than one interval away, which happens when the cap is raised: no
/// frame waits longer than the interval in force.
#[derive(Debug, Default)]
pub(crate) struct FramePacer {
    /// When the next frame is due; `None` before the first frame.
    due: Option<Instant>,
}

impl FramePacer {
    /// A pacer whose first frame starts at once.
    pub(crate) const fn new() -> FramePacer {
        FramePacer { due: None }
    }

    /// How long the frame that is ready at `now` waits before it starts, with frames `interval`
    /// apart. Notes when the frame after it is due.
    pub(crate) fn wait(&mut self, now: Instant, interval: Duration) -> Duration {
        let due = match self.due {
            Some(due) if now < due + interval && due <= now + interval => due,
            _ => now,
        };
        self.due = Some(due + interval);
        due.saturating_duration_since(now)
    }
}
