// SPDX-License-Identifier: GPL-3.0-only
//! A rectangle on the screen and the move parallel to the screen.

use glam::{DVec2, DVec3};

use super::camera::Camera;
use super::gizmo::{GizmoPointer, GizmoSnap, stepped};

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

/// The move, in world millimetres, that keeps the pressed point `anchor` under the pointer. The
/// plane goes through `anchor` and faces the camera; the move is the point under the pointer now
/// minus the point under the pointer at the press, both on that plane. With Ctrl held or the move
/// snap toggle on, the screen-right and screen-up parts of the move are each rounded to the move
/// step.
pub fn screen_move(
    camera: &Camera,
    viewport: DVec2,
    anchor: DVec3,
    pointer: GizmoPointer,
    snap: GizmoSnap,
) -> DVec3 {
    let (forward, right, up) = camera.axes();
    let on_plane = |pixel: DVec2| {
        let ray = camera.ray(pixel, viewport);
        // Ray and plane through `anchor` with normal `forward`; the ray is never parallel to
        // it because every camera ray has a positive component along `forward`.
        ray.at(forward.dot(anchor - ray.origin) / forward.dot(ray.dir))
    };
    let delta = on_plane(pointer.to) - on_plane(pointer.from);
    if snap.move_on || pointer.ctrl {
        right * stepped(delta.dot(right), snap.move_step, true)
            + up * stepped(delta.dot(up), snap.move_step, true)
    } else {
        delta
    }
}

#[cfg(test)]
mod tests;
