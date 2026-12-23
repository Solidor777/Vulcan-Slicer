// SPDX-License-Identifier: GPL-3.0-only
use glam::{DVec2, dvec3};
use vulcan_geom::view::Projection;

use super::{ScreenRect, screen_move};
use crate::{Camera, GizmoPointer, GizmoSnap};

/// The viewport of every test, in points.
const VIEWPORT: DVec2 = DVec2::new(800.0, 600.0);

/// The fixed camera under orthographic projection.
fn ortho() -> Camera {
    Camera {
        projection: Projection::Orthographic { height: 2000.0 },
        ..Camera::fixed()
    }
}

#[test]
fn spanning_orders_the_corners() {
    assert_eq!(
        ScreenRect::spanning(DVec2::new(30.0, 20.0), DVec2::new(10.0, 50.0)),
        ScreenRect {
            min: DVec2::new(10.0, 20.0),
            max: DVec2::new(30.0, 50.0)
        }
    );
}

#[test]
fn a_screen_move_keeps_the_pressed_point_under_the_pointer() {
    let anchor = dvec3(0.0, 100.0, 100.0);
    for camera in [Camera::fixed(), ortho()] {
        let from = camera.project(anchor, VIEWPORT).unwrap();
        let to = DVec2::new(500.0, 200.0);
        let moved = screen_move(
            &camera,
            VIEWPORT,
            anchor,
            GizmoPointer {
                from,
                to,
                ctrl: false,
            },
            GizmoSnap::default(),
        );
        assert!((camera.project(anchor + moved, VIEWPORT).unwrap() - to).length() < 1e-6);
        assert!(moved.dot((camera.target - camera.eye).normalize()).abs() < 1e-6);
    }
}

#[test]
fn ctrl_rounds_the_screen_right_and_up_parts_to_the_move_step() {
    let camera = Camera::fixed();
    let (_, right, up) = camera.axes();
    let anchor = dvec3(0.0, 100.0, 100.0);
    let from = camera.project(anchor, VIEWPORT).unwrap();
    let to = camera
        .project(anchor + right * 47.4 + up * 23.6, VIEWPORT)
        .unwrap();
    let pointer = |ctrl| GizmoPointer { from, to, ctrl };
    let held = screen_move(
        &camera,
        VIEWPORT,
        anchor,
        pointer(true),
        GizmoSnap::default(),
    );
    assert!((held - (right * 47.0 + up * 24.0)).length() < 1e-6);
    let toggled = GizmoSnap {
        move_on: true,
        ..GizmoSnap::default()
    };
    let on = screen_move(&camera, VIEWPORT, anchor, pointer(false), toggled);
    assert!((on - (right * 47.0 + up * 24.0)).length() < 1e-6);
    let free = screen_move(
        &camera,
        VIEWPORT,
        anchor,
        pointer(false),
        GizmoSnap::default(),
    );
    assert!((free - (right * 47.4 + up * 23.6)).length() < 1e-6);
}
