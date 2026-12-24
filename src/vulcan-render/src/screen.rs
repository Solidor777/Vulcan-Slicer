// SPDX-License-Identifier: GPL-3.0-only
//! A rectangle on the screen.

use glam::DVec2;

/// A rectangle on the screen, in points from the top-left corner of the viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRect {
    /// The corner with the smaller x and the smaller y, in points.
    pub min: DVec2,
    /// The corner with the larger x and the larger y, in points.
    pub max: DVec2,
}

impl ScreenRect {
    /// The rectangle whose opposite corners are `a` and `b`, in either order.
    pub fn spanning(a: DVec2, b: DVec2) -> ScreenRect {
        ScreenRect {
            min: a.min(b),
            max: a.max(b),
        }
    }
}

#[cfg(test)]
mod tests;
