// SPDX-License-Identifier: GPL-3.0-only
//! The camera: perspective or orthographic matrices, pointer rays and projection to the screen.

use glam::dcamera::rh::{proj::directx, view};
use glam::{DMat4, DVec2, DVec3};
use vulcan_geom::view::{CameraPose, Projection};

/// A ray from a point along a direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray3 {
    /// Start point, in millimetres.
    pub origin: DVec3,
    /// Direction; its length is 1.
    pub dir: DVec3,
}

impl Ray3 {
    /// The point `t` millimetres along the ray.
    pub fn at(&self, t: f64) -> DVec3 {
        self.origin + self.dir * t
    }
}

/// A camera looking at a target point, with a perspective or an orthographic projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Eye position, in millimetres.
    pub eye: DVec3,
    /// Point looked at, in millimetres.
    pub target: DVec3,
    /// Up direction; need not be a unit vector.
    pub up: DVec3,
    /// How the camera projects the scene: a vertical field of view in radians, or a view height
    /// in millimetres.
    pub projection: Projection,
    /// Near plane distance, in millimetres.
    pub near: f64,
    /// Far plane distance, in millimetres.
    pub far: f64,
}

impl Camera {
    /// The camera of the 3D view: eye (0, 1000, 2000) mm, looking at the origin, Y up, a 45
    /// degree vertical field of view, near plane 10 mm and far plane 100 000 mm.
    pub fn fixed() -> Camera {
        Camera {
            eye: DVec3::new(0.0, 1000.0, 2000.0),
            target: DVec3::ZERO,
            up: DVec3::Y,
            projection: Projection::Perspective {
                fov_y: std::f64::consts::FRAC_PI_4,
            },
            near: 10.0,
            far: 100_000.0,
        }
    }

    /// The camera of a saved pose, with a near plane of 10 mm and a far plane of 100 000 mm.
    pub fn from_pose(pose: &CameraPose) -> Camera {
        Camera {
            eye: pose.eye,
            target: pose.target,
            up: pose.up,
            projection: pose.projection,
            near: 10.0,
            far: 100_000.0,
        }
    }

    /// The pose of this camera orbiting `pivot` (millimetres).
    pub fn to_pose(&self, pivot: DVec3) -> CameraPose {
        CameraPose {
            eye: self.eye,
            target: self.target,
            up: self.up,
            pivot,
            projection: self.projection,
        }
    }

    /// The unit view direction, the right axis and the up axis perpendicular to both, so the
    /// three are an orthonormal right-handed frame (right is forward x up).
    pub(crate) fn axes(&self) -> (DVec3, DVec3, DVec3) {
        let forward = (self.target - self.eye).normalize();
        let right = forward.cross(self.up).normalize();
        (forward, right, right.cross(forward))
    }

    /// The world-to-camera matrix of a right-handed look-at.
    pub fn view(&self) -> DMat4 {
        view::look_at_mat4(self.eye, self.target, self.up.normalize())
    }

    /// The camera-to-clip matrix for a viewport of width over height `aspect`. Clip depth runs
    /// from 0 at the near plane to 1 at the far plane, as wgpu expects. An orthographic view is
    /// `height` millimetres tall and `height * aspect` wide, centred on the view axis. Source:
    /// glam's `dcamera::rh::proj::directx` constructors.
    pub fn projection(&self, aspect: f64) -> DMat4 {
        match self.projection {
            Projection::Perspective { fov_y } => {
                directx::perspective(fov_y, aspect, self.near, self.far)
            }
            Projection::Orthographic { height } => {
                let half_width = height * aspect / 2.0;
                directx::orthographic(
                    -half_width,
                    half_width,
                    -height / 2.0,
                    height / 2.0,
                    self.near,
                    self.far,
                )
            }
        }
    }

    /// The world ray through `pixel`, in points from the top-left corner of a viewport of
    /// `viewport` points. Under perspective the ray starts at the eye; under orthographic
    /// projection every ray has the view direction and starts on the plane through the eye
    /// perpendicular to it, at `eye + right * x + up * y` with `x` and `y` the pixel's offsets
    /// from the view centre in millimetres.
    pub fn ray(&self, pixel: DVec2, viewport: DVec2) -> Ray3 {
        let (forward, right, up) = self.axes();
        match self.projection {
            Projection::Perspective { fov_y } => {
                let half_tan = (fov_y / 2.0).tan();
                let x = (2.0 * pixel.x / viewport.x - 1.0) * half_tan * viewport.x / viewport.y;
                let y = (1.0 - 2.0 * pixel.y / viewport.y) * half_tan;
                Ray3 {
                    origin: self.eye,
                    dir: (right * x + up * y + forward).normalize(),
                }
            }
            Projection::Orthographic { height } => {
                let x = (pixel.x / viewport.x - 0.5) * height * viewport.x / viewport.y;
                let y = (0.5 - pixel.y / viewport.y) * height;
                Ray3 {
                    origin: self.eye + right * x + up * y,
                    dir: forward,
                }
            }
        }
    }

    /// The position of `point` on the screen, in points from the top-left corner of a viewport
    /// of `viewport` points, or `None` for a point at or behind the eye plane.
    pub fn project(&self, point: DVec3, viewport: DVec2) -> Option<DVec2> {
        let in_view = self.view().transform_point3(point);
        if in_view.z >= 0.0 {
            return None;
        }
        let ndc = self
            .projection(viewport.x / viewport.y)
            .project_point3(in_view);
        Some(DVec2::new(
            (ndc.x + 1.0) / 2.0 * viewport.x,
            (1.0 - ndc.y) / 2.0 * viewport.y,
        ))
    }

    /// The millimetres one point of the screen spans at the depth of `point` (its distance along
    /// the view direction). Under orthographic projection the depth does not matter: the size is
    /// the view height over the viewport height.
    pub fn pixel_size_at(&self, point: DVec3, viewport: DVec2) -> f64 {
        match self.projection {
            Projection::Perspective { fov_y } => {
                let depth = -self.view().transform_point3(point).z;
                2.0 * depth * (fov_y / 2.0).tan() / viewport.y
            }
            Projection::Orthographic { height } => height / viewport.y,
        }
    }
}

#[cfg(test)]
mod tests;
