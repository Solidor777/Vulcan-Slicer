// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the camera types.

use std::f64::consts::PI;

use glam::DVec3;

use super::*;

/// A valid orthographic pose looking down at the origin.
fn ortho_pose() -> CameraPose {
    CameraPose {
        eye: DVec3::new(0.0, 3000.0, 0.0),
        target: DVec3::ZERO,
        up: DVec3::NEG_Z,
        pivot: DVec3::ZERO,
        projection: Projection::Orthographic { height: 2000.0 },
    }
}

#[test]
fn camera_ids_round_trip() {
    for camera in ViewCamera::ALL {
        assert_eq!(ViewCamera::from_id(camera.id()), Some(camera));
    }
    assert_eq!(ViewCamera::from_id("side"), None);
}

#[test]
fn only_free_is_not_a_side_camera() {
    for camera in ViewCamera::ALL {
        assert_eq!(camera.is_side(), camera != ViewCamera::Free);
    }
}

#[test]
fn pose_check_names_each_fault() {
    let base = ortho_pose();
    let faulty = |pose: CameraPose| pose.check();
    assert_eq!(
        faulty(CameraPose {
            target: base.eye,
            ..base
        }),
        Err(PoseFault::EyeAtTarget)
    );
    assert_eq!(
        faulty(CameraPose {
            up: DVec3::ZERO,
            ..base
        }),
        Err(PoseFault::BadUp)
    );
    assert_eq!(
        faulty(CameraPose {
            up: DVec3::new(0.0, -2.0, 0.0),
            ..base
        }),
        Err(PoseFault::BadUp)
    );
    let fov = |fov_y| CameraPose {
        projection: Projection::Perspective { fov_y },
        ..base
    };
    assert_eq!(fov(0.0).check(), Err(PoseFault::BadFieldOfView));
    assert_eq!(fov(PI).check(), Err(PoseFault::BadFieldOfView));
    let height = |height| CameraPose {
        projection: Projection::Orthographic { height },
        ..base
    };
    assert_eq!(height(0.0).check(), Err(PoseFault::BadHeight));
    assert_eq!(height(-1.0).check(), Err(PoseFault::BadHeight));
    assert_eq!(
        faulty(CameraPose {
            eye: DVec3::new(f64::NAN, 3000.0, 0.0),
            ..base
        }),
        Err(PoseFault::NotFinite)
    );
    assert_eq!(CameraPose::free_default().check(), Ok(()));
}
