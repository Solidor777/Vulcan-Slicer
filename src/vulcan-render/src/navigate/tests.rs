// SPDX-License-Identifier: GPL-3.0-only
use std::f64::consts::FRAC_PI_8;

use glam::{DVec2, DVec3};
use vulcan_geom::view::{Projection, ViewCamera};

use super::{TILT_LIMIT, frame, orbit, pan, side_camera, zoom};
use crate::Camera;

/// The viewport of every test, in points.
const VIEWPORT: DVec2 = DVec2::new(800.0, 600.0);

/// Millimetre tolerance for positions.
const MM: f64 = 1e-9;

/// The unit view direction of `camera`.
fn forward(camera: &Camera) -> DVec3 {
    (camera.target - camera.eye).normalize()
}

/// The fixed camera made orthographic with the given view height in millimetres.
fn ortho(height: f64) -> Camera {
    Camera {
        projection: Projection::Orthographic { height },
        ..Camera::fixed()
    }
}

/// The view height of an orthographic camera, in millimetres.
fn height_of(camera: &Camera) -> f64 {
    match camera.projection {
        Projection::Orthographic { height } => height,
        Projection::Perspective { .. } => panic!("not orthographic"),
    }
}

#[test]
fn orbit_keeps_the_distances_to_the_pivot() {
    let start = Camera::fixed();
    let pivot = DVec3::new(100.0, 0.0, 0.0);
    let result = orbit(&start, pivot, DVec2::new(120.0, -40.0));
    assert!(((result.eye - pivot).length() - (start.eye - pivot).length()).abs() < MM);
    assert!(((result.target - pivot).length() - (start.target - pivot).length()).abs() < MM);
}

#[test]
fn orbit_right_turns_the_eye_toward_minus_x_from_the_front() {
    let front = Camera {
        eye: DVec3::new(0.0, -2000.0, 1000.0),
        target: DVec3::ZERO,
        ..Camera::fixed()
    };
    let result = orbit(&front, DVec3::ZERO, DVec2::new(50.0, 0.0));
    assert!(result.eye.x < 0.0);
}

#[test]
fn orbit_down_raises_the_eye() {
    let start = Camera::fixed();
    let result = orbit(&start, DVec3::ZERO, DVec2::new(0.0, 30.0));
    assert!(result.eye.z > start.eye.z);
}

#[test]
fn orbit_tilt_stops_one_degree_short_of_straight_down() {
    let result = orbit(&Camera::fixed(), DVec3::ZERO, DVec2::new(0.0, 100_000.0));
    assert!((forward(&result).z + TILT_LIMIT.sin()).abs() < 1e-9);
}

#[test]
fn orbit_tilt_stops_one_degree_short_of_straight_up() {
    let result = orbit(&Camera::fixed(), DVec3::ZERO, DVec2::new(0.0, -100_000.0));
    assert!((forward(&result).z - TILT_LIMIT.sin()).abs() < 1e-9);
}

#[test]
fn orbit_keeps_world_z_as_up() {
    let result = orbit(&Camera::fixed(), DVec3::ZERO, DVec2::new(20.0, 20.0));
    assert_eq!(result.up, DVec3::Z);
}

/// Pans `camera` from the viewport centre to (460, 250) and checks that the point at the
/// target's depth under the centre now projects there.
fn assert_pan_keeps_the_point(camera: Camera) {
    let from = DVec2::new(400.0, 300.0);
    let to = DVec2::new(460.0, 250.0);
    let point = camera.ray(from, VIEWPORT);
    let depth =
        (camera.target - point.origin).dot(forward(&camera)) / point.dir.dot(forward(&camera));
    let pressed = point.at(depth);
    let panned = pan(&camera, from, to, VIEWPORT);
    let at = panned.project(pressed, VIEWPORT).unwrap();
    assert!((at - to).length() < 1e-6, "{at:?}");
}

#[test]
fn pan_keeps_the_pressed_point_under_the_pointer_in_perspective() {
    assert_pan_keeps_the_point(Camera::fixed());
}

#[test]
fn pan_keeps_the_pressed_point_under_the_pointer_in_orthographic() {
    assert_pan_keeps_the_point(ortho(2000.0));
}

#[test]
fn zoom_in_perspective_keeps_the_point_under_the_pointer() {
    let camera = Camera::fixed();
    let hit = DVec3::ZERO;
    let pixel = camera.project(hit, VIEWPORT).unwrap();
    let zoomed = zoom(&camera, pixel, VIEWPORT, 1.2, Some(hit));
    let at = zoomed.project(hit, VIEWPORT).unwrap();
    assert!((at - pixel).length() < 1e-6);
}

#[test]
fn zoom_never_passes_the_near_plane() {
    let camera = Camera::fixed();
    let hit = DVec3::ZERO;
    let pixel = camera.project(hit, VIEWPORT).unwrap();
    let zoomed = zoom(&camera, pixel, VIEWPORT, 1e6, Some(hit));
    let depth = (hit - zoomed.eye).dot(forward(&zoomed));
    assert!(depth >= camera.near - MM, "{depth}");
}

#[test]
fn zoom_in_orthographic_scales_the_height_and_keeps_the_point() {
    let camera = ortho(2000.0);
    let pixel = DVec2::new(600.0, 150.0);
    let before = camera.ray(pixel, VIEWPORT).at(500.0);
    let zoomed = zoom(&camera, pixel, VIEWPORT, 1.2, None);
    assert!((height_of(&zoomed) - 2000.0 / 1.2).abs() < MM);
    let at = zoomed.project(before, VIEWPORT).unwrap();
    assert!((at - pixel).length() < 1e-6);
}

#[test]
fn frame_fits_a_known_sphere_in_perspective() {
    let start = Camera::fixed();
    let centre = DVec3::new(100.0, 200.0, -50.0);
    let framed = frame(&start, centre, 300.0, 1.0);
    assert_eq!(framed.target, centre);
    let ratio = 300.0 / (framed.eye - centre).length();
    assert!((ratio - FRAC_PI_8.sin()).abs() < 1e-12);
    assert!((forward(&framed) - forward(&start)).length() < 1e-12);
}

#[test]
fn frame_fits_a_known_sphere_in_orthographic() {
    let centre = DVec3::new(100.0, 200.0, -50.0);
    let framed = frame(&ortho(1000.0), centre, 300.0, 0.5);
    assert!((height_of(&framed) - 2.0 * 300.0 * 2.0).abs() < MM);
    assert_eq!(framed.target, centre);
}

#[test]
fn a_small_framed_sphere_is_not_cut_by_the_near_plane() {
    let start = Camera::fixed();
    let framed = frame(&start, DVec3::ZERO, 4.0, 1.0);
    assert!(
        framed.eye.length() - 4.0 >= framed.near - MM,
        "{}",
        framed.eye
    );
}

#[test]
fn each_side_camera_looks_along_its_table_direction() {
    let table = [
        (ViewCamera::Front, DVec3::Y, DVec3::Z),
        (ViewCamera::Back, DVec3::NEG_Y, DVec3::Z),
        (ViewCamera::Left, DVec3::X, DVec3::Z),
        (ViewCamera::Right, DVec3::NEG_X, DVec3::Z),
        (ViewCamera::Top, DVec3::NEG_Z, DVec3::Y),
        (ViewCamera::Bottom, DVec3::Z, DVec3::NEG_Y),
    ];
    for (which, direction, up) in table {
        let camera = side_camera(which, DVec3::ZERO, 500.0, 4.0 / 3.0).unwrap();
        assert!((forward(&camera) - direction).length() < 1e-12, "{which:?}");
        assert!((camera.up - up).length() < 1e-12, "{which:?}");
        assert!(matches!(camera.projection, Projection::Orthographic { .. }));
    }
}

/// Z is up on the screen: with the default camera a point above the plate's middle appears higher
/// than the middle, and in the Top view the back of the plate is at the top.
#[test]
fn up_on_the_screen_is_z_by_default_and_y_from_the_top() {
    let camera = Camera::fixed();
    let middle = camera.target;
    let above = camera.project(middle + DVec3::Z * 100.0, VIEWPORT).unwrap();
    assert!(above.y < camera.project(middle, VIEWPORT).unwrap().y);
    let top = side_camera(ViewCamera::Top, middle, 500.0, 4.0 / 3.0).unwrap();
    let back = top.project(middle + DVec3::Y * 100.0, VIEWPORT).unwrap();
    let at = top.project(middle, VIEWPORT).unwrap();
    assert!(back.y < at.y && (back.x - at.x).abs() < 1e-9);
}

#[test]
fn side_camera_of_free_is_none() {
    assert!(side_camera(ViewCamera::Free, DVec3::ZERO, 500.0, 1.0).is_none());
}
