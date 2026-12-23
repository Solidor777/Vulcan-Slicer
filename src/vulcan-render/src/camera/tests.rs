// SPDX-License-Identifier: GPL-3.0-only
use glam::{DVec2, DVec3};

use vulcan_geom::view::{CameraPose, Projection};

use super::Camera;

/// The viewport of every test, in points.
const VIEWPORT: DVec2 = DVec2::new(800.0, 600.0);

#[test]
fn the_fixed_camera_sees_its_target_at_the_viewport_centre() {
    let camera = Camera::fixed();
    let at = camera.project(camera.target, VIEWPORT).unwrap();
    assert!((at - DVec2::new(400.0, 300.0)).length() < 1e-9);
}

#[test]
fn a_ray_through_a_projected_point_passes_through_it() {
    let camera = Camera::fixed();
    let p = DVec3::new(100.0, 200.0, 50.0);
    let ray = camera.ray(camera.project(p, VIEWPORT).unwrap(), VIEWPORT);
    let along = (p - ray.origin).dot(ray.dir);
    assert!((ray.at(along) - p).length() < 1e-6);
}

#[test]
fn a_point_behind_the_camera_does_not_project() {
    let camera = Camera::fixed();
    let behind = camera.eye * 2.0 - camera.target;
    assert_eq!(camera.project(behind, VIEWPORT), None);
}

#[test]
fn pixel_size_grows_with_distance() {
    let camera = Camera::fixed();
    let view_direction = (camera.target - camera.eye).normalize();
    let near = camera.pixel_size_at(camera.target, VIEWPORT);
    let far = camera.pixel_size_at(camera.target + view_direction * 1000.0, VIEWPORT);
    assert!(far > near);
}

/// The fixed camera made orthographic with a view height of 2000 mm.
fn ortho() -> Camera {
    Camera {
        projection: Projection::Orthographic { height: 2000.0 },
        ..Camera::fixed()
    }
}

#[test]
fn orthographic_rays_are_parallel_to_the_view_direction() {
    let camera = ortho();
    let direction = (camera.target - camera.eye).normalize();
    let a = camera.ray(DVec2::new(10.0, 20.0), VIEWPORT);
    let b = camera.ray(DVec2::new(700.0, 500.0), VIEWPORT);
    assert!((a.dir - b.dir).length() < 1e-12);
    assert!((a.dir - direction).length() < 1e-12);
}

#[test]
fn orthographic_rays_and_projection_round_trip() {
    let camera = ortho();
    for pixel in [
        DVec2::new(400.0, 300.0),
        DVec2::new(30.0, 40.0),
        DVec2::new(750.0, 580.0),
    ] {
        for t in [500.0, 3000.0] {
            let at = camera
                .project(camera.ray(pixel, VIEWPORT).at(t), VIEWPORT)
                .unwrap();
            assert!((at - pixel).length() < 1e-6, "{at:?} {pixel:?}");
        }
    }
}

#[test]
fn orthographic_pixel_size_is_height_over_viewport_height() {
    let size = ortho().pixel_size_at(DVec3::new(5.0, 6.0, 7.0), VIEWPORT);
    assert!((size - 2000.0 / 600.0).abs() < 1e-12);
}

#[test]
fn pose_round_trips_through_the_camera() {
    let perspective = CameraPose::free_default();
    let orthographic = CameraPose {
        eye: DVec3::new(10.0, 20.0, 30.0),
        target: DVec3::new(-5.0, 0.0, 1.0),
        up: DVec3::new(0.0, 0.5, 1.0),
        pivot: DVec3::new(1.0, 2.0, 3.0),
        projection: Projection::Orthographic { height: 1234.0 },
    };
    for pose in [perspective, orthographic] {
        assert_eq!(Camera::from_pose(&pose).to_pose(pose.pivot), pose);
    }
}
