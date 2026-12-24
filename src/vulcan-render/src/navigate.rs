// SPDX-License-Identifier: GPL-3.0-only
//! Camera navigation as pure functions: orbit, pan, zoom, framing and the six side cameras.
//!
//! Every function takes the camera as it was at the start of the gesture and returns a new
//! camera, so repeated steps never accumulate error. The maths is vector algebra over the
//! right-handed, Z-up, millimetre world space; the look-at and orthographic matrices come from
//! glam's documented constructors in `Camera`.

use std::f64::consts::PI;

use glam::{DQuat, DVec2, DVec3};
use vulcan_geom::view::{Projection, ViewCamera};

use super::Camera;

/// Radians of orbit per point of pointer travel.
pub const ORBIT_RADIANS_PER_POINT: f64 = 0.01;

/// The largest elevation of the view direction above or below level, in radians (89 degrees).
pub const TILT_LIMIT: f64 = 89.0 * PI / 180.0;

/// The camera after the pointer travelled `moved` points since the press, orbiting `pivot`
/// (millimetres).
///
/// Horizontal travel turns the eye and target about the world Z axis through the pivot by
/// `-moved.x * ORBIT_RADIANS_PER_POINT`. Vertical travel then turns them about the camera's right
/// axis through the pivot so the elevation of the view direction changes by
/// `-moved.y * ORBIT_RADIANS_PER_POINT` (pointer down raises the eye), held within
/// ±`TILT_LIMIT`. The up direction becomes +Z and the distances from the pivot to the eye and
/// to the target are kept.
pub fn orbit(start: &Camera, pivot: DVec3, moved: DVec2) -> Camera {
    let yaw = DQuat::from_axis_angle(DVec3::Z, -moved.x * ORBIT_RADIANS_PER_POINT);
    let forward = (start.target - start.eye).normalize();
    let right = (yaw * forward.cross(start.up).normalize()).normalize();
    let elevation = forward.z.clamp(-1.0, 1.0).asin();
    let wanted = (elevation - moved.y * ORBIT_RADIANS_PER_POINT).clamp(-TILT_LIMIT, TILT_LIMIT);
    // A positive turn about the right axis raises the view direction.
    let tilt = DQuat::from_axis_angle(right, wanted - elevation);
    let turn = tilt * yaw;
    Camera {
        eye: pivot + turn * (start.eye - pivot),
        target: pivot + turn * (start.target - pivot),
        up: DVec3::Z,
        ..*start
    }
}

/// The point under `pixel` on the plane through the camera's target perpendicular to the view
/// direction, in millimetres.
fn point_at_target_depth(camera: &Camera, pixel: DVec2, viewport: DVec2) -> DVec3 {
    let ray = camera.ray(pixel, viewport);
    let forward = (camera.target - camera.eye).normalize();
    ray.at((camera.target - ray.origin).dot(forward) / ray.dir.dot(forward))
}

/// The camera after the pointer moved from `from` to `to` (points from the top-left corner of
/// a viewport of `viewport` points), so the point that was under `from` is under `to`.
///
/// Under perspective the point is taken at the target's depth; under orthographic projection on
/// the plane through the target. The eye and target move together in the view plane.
pub fn pan(start: &Camera, from: DVec2, to: DVec2, viewport: DVec2) -> Camera {
    let shift =
        point_at_target_depth(start, from, viewport) - point_at_target_depth(start, to, viewport);
    Camera {
        eye: start.eye + shift,
        target: start.target + shift,
        ..*start
    }
}

/// The camera after a zoom of `factor` (above 1 zooms in) about `pixel`.
///
/// Perspective: with `P` the `hit`, or the point at the target's depth along the ray through
/// `pixel`, the eye and target move by `(P - eye) * (1 - 1 / factor)`, so `P` stays at `pixel`;
/// the factor is reduced so the eye never comes nearer to `P` than the near plane along the view
/// direction. Orthographic: the height becomes `height / factor` and the eye and target move in
/// the view plane so the point under `pixel` stays there.
pub fn zoom(
    camera: &Camera,
    pixel: DVec2,
    viewport: DVec2,
    factor: f64,
    hit: Option<DVec3>,
) -> Camera {
    match camera.projection {
        Projection::Perspective { .. } => {
            let point = hit.unwrap_or_else(|| point_at_target_depth(camera, pixel, viewport));
            let forward = (camera.target - camera.eye).normalize();
            let depth = (point - camera.eye).dot(forward);
            let factor = if factor > 1.0 {
                factor.min((depth / camera.near).max(1.0))
            } else {
                factor
            };
            let shift = (point - camera.eye) * (1.0 - 1.0 / factor);
            Camera {
                eye: camera.eye + shift,
                target: camera.target + shift,
                ..*camera
            }
        }
        Projection::Orthographic { height } => {
            let under = camera.ray(pixel, viewport).origin;
            let shift = (under - camera.eye) * (1.0 - 1.0 / factor);
            Camera {
                eye: camera.eye + shift,
                target: camera.target + shift,
                projection: Projection::Orthographic {
                    height: height / factor,
                },
                ..*camera
            }
        }
    }
}

/// The camera with the same view direction and projection kind that fits a sphere of `radius`
/// millimetres at `centre` in a viewport of width over height `aspect`, with the target at the
/// centre.
///
/// Perspective: the eye is at `centre - forward * radius / sin(min(fov_y, fov_x) / 2)` with
/// `fov_x = 2 * atan(tan(fov_y / 2) * aspect)`, the distance at which the sphere touches the
/// narrower field of view, or at `near + radius` when that is farther, so that the near plane
/// cuts nothing off. Orthographic: the height is `2 * radius * max(1, 1 / aspect)` and the
/// eye is at `centre - forward * (radius + 2 * near)`.
pub fn frame(camera: &Camera, centre: DVec3, radius: f64, aspect: f64) -> Camera {
    let forward = (camera.target - camera.eye).normalize();
    let (projection, distance) = match camera.projection {
        Projection::Perspective { fov_y } => {
            let fov_x = 2.0 * ((fov_y / 2.0).tan() * aspect).atan();
            let touching = radius / (fov_y.min(fov_x) / 2.0).sin();
            (camera.projection, touching.max(camera.near + radius))
        }
        Projection::Orthographic { .. } => (
            Projection::Orthographic {
                height: 2.0 * radius * (1.0_f64).max(1.0 / aspect),
            },
            radius + 2.0 * camera.near,
        ),
    };
    Camera {
        eye: centre - forward * distance,
        target: centre,
        projection,
        ..*camera
    }
}

/// The orthographic camera of a side view framed on a sphere (see [`frame`]), or `None` for
/// `ViewCamera::Free`.
///
/// Front looks toward +Y, Back toward -Y, Left toward +X and Right toward -X, all with up +Z; Top
/// looks toward -Z with up +Y and Bottom toward +Z with up -Y. X runs right on the screen in
/// Front, Top and Bottom.
pub fn side_camera(camera: ViewCamera, centre: DVec3, radius: f64, aspect: f64) -> Option<Camera> {
    let (direction, up) = match camera {
        ViewCamera::Free => return None,
        ViewCamera::Front => (DVec3::Y, DVec3::Z),
        ViewCamera::Back => (DVec3::NEG_Y, DVec3::Z),
        ViewCamera::Left => (DVec3::X, DVec3::Z),
        ViewCamera::Right => (DVec3::NEG_X, DVec3::Z),
        ViewCamera::Top => (DVec3::NEG_Z, DVec3::Y),
        ViewCamera::Bottom => (DVec3::Z, DVec3::NEG_Y),
    };
    let base = Camera {
        eye: centre - direction,
        target: centre,
        up,
        projection: Projection::Orthographic { height: 1.0 },
        ..Camera::fixed()
    };
    Some(frame(&base, centre, radius, aspect))
}

#[cfg(test)]
mod tests;
