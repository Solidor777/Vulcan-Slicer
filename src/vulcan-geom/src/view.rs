// SPDX-License-Identifier: GPL-3.0-only
//! The camera types: the seven cameras, their poses and how they project.

use std::f64::consts::{FRAC_PI_4, PI};

use glam::DVec3;

#[cfg(test)]
mod tests;

/// The relative cross-product length at or below which an up direction counts as parallel to the
/// view direction.
const PARALLEL_TOLERANCE: f64 = 1e-9;

/// One of the seven cameras of a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ViewCamera {
    /// The free camera; perspective or orthographic.
    Free,
    /// The camera looking down.
    Top,
    /// The camera looking up.
    Bottom,
    /// The camera looking at the front.
    Front,
    /// The camera looking at the back.
    Back,
    /// The camera looking at the left side.
    Left,
    /// The camera looking at the right side.
    Right,
}

impl ViewCamera {
    /// Every camera, in declaration order.
    pub const ALL: [ViewCamera; 7] = [
        ViewCamera::Free,
        ViewCamera::Top,
        ViewCamera::Bottom,
        ViewCamera::Front,
        ViewCamera::Back,
        ViewCamera::Left,
        ViewCamera::Right,
    ];

    /// The id stored in files.
    pub fn id(self) -> &'static str {
        match self {
            ViewCamera::Free => "free",
            ViewCamera::Top => "top",
            ViewCamera::Bottom => "bottom",
            ViewCamera::Front => "front",
            ViewCamera::Back => "back",
            ViewCamera::Left => "left",
            ViewCamera::Right => "right",
        }
    }

    /// The camera with the given file id, or `None` for an unknown id.
    pub fn from_id(id: &str) -> Option<ViewCamera> {
        ViewCamera::ALL.into_iter().find(|camera| camera.id() == id)
    }

    /// Whether this is one of the six side cameras, which are always orthographic.
    pub fn is_side(self) -> bool {
        self != ViewCamera::Free
    }
}

/// How a camera projects the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Projection {
    /// Perspective projection.
    Perspective {
        /// The vertical field of view, in radians.
        fov_y: f64,
    },
    /// Orthographic projection.
    Orthographic {
        /// The height of the view volume, in millimetres.
        height: f64,
    },
}

/// Why a camera pose is not usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PoseFault {
    /// A coordinate or the projection value is not finite.
    #[error("a camera value is not a finite number")]
    NotFinite,
    /// The eye and the target are the same point.
    #[error("the camera eye is at its target")]
    EyeAtTarget,
    /// The up direction has no length or is parallel to the view direction.
    #[error("the camera up direction is zero or parallel to the view direction")]
    BadUp,
    /// The vertical field of view is not between 0 and pi radians, exclusive.
    #[error("the vertical field of view is not between 0 and pi radians")]
    BadFieldOfView,
    /// The orthographic height is not above zero.
    #[error("the orthographic height is not above zero")]
    BadHeight,
}

/// Where a camera stands and how it projects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    /// The eye position, in millimetres.
    pub eye: DVec3,
    /// The point looked at, in millimetres.
    pub target: DVec3,
    /// The up direction; any length above zero.
    pub up: DVec3,
    /// The point the camera orbits, in millimetres.
    pub pivot: DVec3,
    /// The projection.
    pub projection: Projection,
}

impl CameraPose {
    /// The pose of a new free camera: eye (0, 1000, 2000) mm, target at the origin, up +Y, pivot at
    /// the origin, a 45 degree vertical field of view.
    pub fn free_default() -> CameraPose {
        CameraPose {
            eye: DVec3::new(0.0, 1000.0, 2000.0),
            target: DVec3::ZERO,
            up: DVec3::Y,
            pivot: DVec3::ZERO,
            projection: Projection::Perspective { fov_y: FRAC_PI_4 },
        }
    }

    /// Checks that the pose can drive a camera.
    ///
    /// # Errors
    ///
    /// Returns the first fault found, in the order of [`PoseFault`]'s variants.
    pub fn check(&self) -> Result<(), PoseFault> {
        let projection_value = match self.projection {
            Projection::Perspective { fov_y } => fov_y,
            Projection::Orthographic { height } => height,
        };
        let points_finite = [self.eye, self.target, self.up, self.pivot]
            .iter()
            .all(|point| point.is_finite());
        if !points_finite || !projection_value.is_finite() {
            return Err(PoseFault::NotFinite);
        }
        if self.eye == self.target {
            return Err(PoseFault::EyeAtTarget);
        }
        let view = self.target - self.eye;
        let up_length = self.up.length();
        if up_length == 0.0
            || self.up.cross(view).length() <= PARALLEL_TOLERANCE * up_length * view.length()
        {
            return Err(PoseFault::BadUp);
        }
        match self.projection {
            Projection::Perspective { fov_y } if !(fov_y > 0.0 && fov_y < PI) => {
                Err(PoseFault::BadFieldOfView)
            }
            Projection::Orthographic { height } if height <= 0.0 => Err(PoseFault::BadHeight),
            _ => Ok(()),
        }
    }
}
