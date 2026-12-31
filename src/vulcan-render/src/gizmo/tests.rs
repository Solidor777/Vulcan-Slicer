// SPDX-License-Identifier: GPL-3.0-only
use std::f64::consts::{FRAC_PI_4, PI};

use glam::{DMat3, DVec2, DVec3};
use vulcan_geom::view::{Projection, ViewCamera};

use super::{Axis, Gizmo, GizmoChange, GizmoMode, GizmoPointer, GizmoSnap, Handle};
use crate::navigate::side_camera;
use crate::{Camera, Palette};

/// The viewport of every test, in points.
const VIEWPORT: DVec2 = DVec2::new(800.0, 600.0);

/// The camera of the tests: in front of the origin and above it, looking down and toward the
/// back, so X runs right across the screen and the YZ plane at x = 0 is seen edge on.
fn facing() -> Camera {
    Camera {
        eye: DVec3::new(0.0, -2000.0, 1000.0),
        target: DVec3::ZERO,
        ..Camera::fixed()
    }
}

/// The screen position, in points, of a world point.
fn screen(p: DVec3) -> DVec2 {
    facing().project(p, VIEWPORT).unwrap()
}

/// A pointer movement between the screen positions of two world points.
fn between(from: DVec3, to: DVec3, ctrl: bool) -> GizmoPointer {
    GizmoPointer {
        from: screen(from),
        to: screen(to),
        ctrl,
    }
}

/// Drags `handle` with the fixed camera.
fn drag(gizmo: &Gizmo, handle: Handle, pointer: GizmoPointer) -> GizmoChange {
    gizmo.drag(handle, pointer, &facing(), VIEWPORT)
}

/// The offset of a move.
fn move_of(change: GizmoChange) -> DVec3 {
    match change {
        GizmoChange::Move(by) => by,
        other => panic!("not a move: {other:?}"),
    }
}

/// The rotation matrix of a turn.
fn turn_of(change: GizmoChange) -> DMat3 {
    match change {
        GizmoChange::Turn { axis, angle } => DMat3::from_axis_angle(axis, angle),
        other => panic!("not a turn: {other:?}"),
    }
}

/// The factors of a scale.
fn scale_of(change: GizmoChange) -> DVec3 {
    match change {
        GizmoChange::Scale(factors) => factors,
        other => panic!("not a scale: {other:?}"),
    }
}

/// The unit vector of a world axis.
fn axis_unit(axis: Axis) -> DVec3 {
    DMat3::IDENTITY.col(axis.index())
}

/// Asserts that two vectors are within 1e-6 of each other.
fn assert_vec(actual: DVec3, expected: DVec3) {
    assert!(
        (actual - expected).length() < 1e-6,
        "{actual} != {expected}"
    );
}

/// Asserts that two matrices are equal to within 1e-9 in every element.
fn assert_mat(actual: DMat3, expected: DMat3) {
    let off = (actual - expected).abs().to_cols_array();
    assert!(off.iter().all(|d| *d < 1e-9), "{actual} != {expected}");
}

/// A gizmo of `mode` at `centre` with world axes and the default snap settings.
fn world_gizmo(mode: GizmoMode, centre: DVec3) -> Gizmo {
    Gizmo {
        mode,
        centre,
        axes: DMat3::IDENTITY,
        snap: GizmoSnap::default(),
    }
}

/// A gizmo of `mode` at the origin with the given axes and snap settings.
fn configured_gizmo(mode: GizmoMode, axes: DMat3, snap: GizmoSnap) -> Gizmo {
    Gizmo {
        mode,
        centre: DVec3::ZERO,
        axes,
        snap,
    }
}

/// A pointer movement on the centre box, `from` and `to` points right of the gizmo centre.
fn radial(from: f64, to: f64, ctrl: bool) -> GizmoPointer {
    let at = screen(DVec3::ZERO);
    GizmoPointer {
        from: at + DVec2::new(from, 0.0),
        to: at + DVec2::new(to, 0.0),
        ctrl,
    }
}

#[test]
fn each_handle_is_hit_where_it_is_drawn() {
    let camera = facing();
    let unit = camera.pixel_size_at(DVec3::ZERO, VIEWPORT);
    let ring_x = DVec3::new(0.0, -71.554_175_279_993_27, 35.777_087_639_996_63);
    let ring_diagonal = 80.0 * std::f64::consts::FRAC_1_SQRT_2;
    let cases = [
        (GizmoMode::Move, Handle::Arrow(Axis::X), DVec3::X * 60.0),
        (GizmoMode::Move, Handle::Arrow(Axis::Y), DVec3::Y * 60.0),
        (GizmoMode::Move, Handle::Arrow(Axis::Z), DVec3::Z * 60.0),
        (
            GizmoMode::Move,
            Handle::Plane(Axis::Y),
            DVec3::new(35.0, 0.0, 35.0),
        ),
        (
            GizmoMode::Move,
            Handle::Plane(Axis::Z),
            DVec3::new(35.0, 35.0, 0.0),
        ),
        (GizmoMode::Turn, Handle::Ring(Axis::X), ring_x),
        (
            GizmoMode::Turn,
            Handle::Ring(Axis::Y),
            DVec3::new(ring_diagonal, 0.0, ring_diagonal),
        ),
        (
            GizmoMode::Turn,
            Handle::Ring(Axis::Z),
            DVec3::new(ring_diagonal, ring_diagonal, 0.0),
        ),
        (GizmoMode::Scale, Handle::ScaleBox(Axis::X), DVec3::X * 90.0),
        (GizmoMode::Scale, Handle::ScaleBox(Axis::Y), DVec3::Y * 90.0),
        (GizmoMode::Scale, Handle::ScaleBox(Axis::Z), DVec3::Z * 90.0),
        (GizmoMode::Scale, Handle::ScaleCentre, DVec3::ZERO),
    ];
    for (mode, handle, offset) in cases {
        let gizmo = Gizmo {
            mode,
            centre: DVec3::ZERO,
            axes: DMat3::IDENTITY,
            snap: GizmoSnap::default(),
        };
        let pointer = screen(offset * unit);
        assert_eq!(
            gizmo.hit(&camera, VIEWPORT, pointer),
            Some(handle),
            "{handle:?}"
        );
    }
}

/// A press within 12 points of the X arrow takes it; 13 points away it does not.
#[test]
fn a_press_within_twelve_points_of_a_handle_takes_it() {
    let camera = facing();
    let gizmo = world_gizmo(GizmoMode::Move, DVec3::ZERO);
    let unit = camera.pixel_size_at(DVec3::ZERO, VIEWPORT);
    let middle = screen(DVec3::X * 60.0 * unit);
    let along = (screen(DVec3::X * 90.0 * unit) - screen(DVec3::ZERO)).normalize();
    let away = DVec2::new(along.y, -along.x);
    let eleven_away = middle + away * 11.0;
    let thirteen_away = middle + away * 13.0;
    assert_eq!(
        gizmo.hit(&camera, VIEWPORT, eleven_away),
        Some(Handle::Arrow(Axis::X))
    );
    assert_eq!(gizmo.hit(&camera, VIEWPORT, thirteen_away), None);
}

#[test]
fn a_pointer_far_from_the_gizmo_hits_nothing() {
    let camera = facing();
    for mode in [GizmoMode::Move, GizmoMode::Turn, GizmoMode::Scale] {
        let gizmo = Gizmo {
            mode,
            centre: DVec3::ZERO,
            axes: DMat3::IDENTITY,
            snap: GizmoSnap::default(),
        };
        let pointer = screen(DVec3::ZERO) + DVec2::new(300.0, 0.0);
        assert_eq!(gizmo.hit(&camera, VIEWPORT, pointer), None);
    }
}

#[test]
fn the_gizmo_keeps_its_screen_size_at_any_distance() {
    let camera = facing();
    for y in [0.0, 3000.0] {
        let gizmo = Gizmo {
            mode: GizmoMode::Move,
            centre: DVec3::new(0.0, y, 0.0),
            axes: DMat3::IDENTITY,
            snap: GizmoSnap::default(),
        };
        let drawing = gizmo.drawing(&camera, VIEWPORT, None, &Palette::PRINT);
        let arrow = drawing
            .lines
            .iter()
            .find(|line| line.colour == Axis::X.colour(&Palette::PRINT))
            .unwrap();
        let from = camera.project(arrow.from, VIEWPORT).unwrap();
        let to = camera.project(arrow.to, VIEWPORT).unwrap();
        assert!(((to - from).length() - 90.0).abs() < 0.5, "y = {y}");
    }
}

#[test]
fn the_highlighted_handle_is_drawn_in_the_highlight_colour() {
    let gizmo = Gizmo {
        mode: GizmoMode::Move,
        centre: DVec3::ZERO,
        axes: DMat3::IDENTITY,
        snap: GizmoSnap::default(),
    };
    let under = Some(Handle::Arrow(Axis::Y));
    let drawing = gizmo.drawing(&facing(), VIEWPORT, under, &Palette::PRINT);
    assert!(
        drawing
            .lines
            .iter()
            .any(|l| l.colour == super::highlight_colour(&Palette::PRINT))
    );
    assert!(
        drawing
            .lines
            .iter()
            .any(|l| l.colour == Axis::X.colour(&Palette::PRINT))
    );
}

#[test]
fn an_arrow_moves_along_its_axis_only() {
    let gizmo = world_gizmo(GizmoMode::Move, DVec3::ZERO);
    let pointer = between(DVec3::X * 100.0, DVec3::X * 150.0, false);
    let by = move_of(drag(&gizmo, Handle::Arrow(Axis::X), pointer));
    assert_vec(by, DVec3::new(50.0, 0.0, 0.0));
}

#[test]
fn the_ground_square_moves_in_the_ground_plane() {
    let gizmo = world_gizmo(GizmoMode::Move, DVec3::ZERO);
    let pointer = between(
        DVec3::new(30.0, 30.0, 0.0),
        DVec3::new(80.0, -20.0, 0.0),
        false,
    );
    let by = move_of(drag(&gizmo, Handle::Plane(Axis::Z), pointer));
    assert_vec(by, DVec3::new(50.0, -50.0, 0.0));
}

#[test]
fn a_ring_turns_about_its_axis() {
    let gizmo = world_gizmo(GizmoMode::Turn, DVec3::ZERO);
    let turn = DMat3::from_rotation_z(30.0_f64.to_radians());
    let pointer = between(DVec3::X * 100.0, turn * (DVec3::X * 100.0), false);
    assert_mat(turn_of(drag(&gizmo, Handle::Ring(Axis::Z), pointer)), turn);
}

#[test]
fn ctrl_snaps_a_move_to_a_millimetre() {
    let gizmo = world_gizmo(GizmoMode::Move, DVec3::ZERO);
    let pointer = between(DVec3::X * 100.0, DVec3::X * 147.4, true);
    let by = move_of(drag(&gizmo, Handle::Arrow(Axis::X), pointer));
    assert_vec(by, DVec3::new(47.0, 0.0, 0.0));
}

#[test]
fn ctrl_snaps_a_turn_to_15_degrees() {
    let gizmo = world_gizmo(GizmoMode::Turn, DVec3::ZERO);
    let turn = DMat3::from_rotation_z(37.0_f64.to_radians());
    let pointer = between(DVec3::X * 100.0, turn * (DVec3::X * 100.0), true);
    let want = DMat3::from_rotation_z(30.0_f64.to_radians());
    assert_mat(turn_of(drag(&gizmo, Handle::Ring(Axis::Z), pointer)), want);
}

#[test]
fn ctrl_snaps_a_scale_to_10_percent() {
    let gizmo = world_gizmo(GizmoMode::Scale, DVec3::ZERO);
    let factors = scale_of(drag(&gizmo, Handle::ScaleCentre, radial(0.0, 45.0, true)));
    assert_vec(factors, DVec3::splat(1.4));
}

#[test]
fn the_centre_box_scales_all_three_axes_alike() {
    let gizmo = world_gizmo(GizmoMode::Scale, DVec3::ZERO);
    let factors = scale_of(drag(&gizmo, Handle::ScaleCentre, radial(5.0, 50.0, false)));
    assert_vec(factors, DVec3::splat(std::f64::consts::SQRT_2));
}

#[test]
fn a_scale_never_reaches_zero() {
    let gizmo = world_gizmo(GizmoMode::Scale, DVec3::ZERO);
    for ctrl in [false, true] {
        let past = between(DVec3::X * 100.0, DVec3::X * -100.0, ctrl);
        let along = scale_of(drag(&gizmo, Handle::ScaleBox(Axis::X), past));
        let onto = scale_of(drag(
            &gizmo,
            Handle::ScaleCentre,
            radial(0.0, -2000.0, ctrl),
        ));
        assert!(along.min_element() > 0.0, "{along}");
        assert!(onto.min_element() > 0.0, "{onto}");
    }
}

#[test]
fn a_ray_parallel_to_the_arrow_changes_nothing() {
    let camera = side_camera(ViewCamera::Top, DVec3::ZERO, 400.0, 4.0 / 3.0).unwrap();
    let gizmo = world_gizmo(GizmoMode::Move, DVec3::ZERO);
    let pointer = GizmoPointer {
        from: DVec2::new(400.0, 300.0),
        to: DVec2::new(450.0, 250.0),
        ctrl: false,
    };
    let change = gizmo.drag(Handle::Arrow(Axis::Z), pointer, &camera, VIEWPORT);
    assert_eq!(change, GizmoChange::Move(DVec3::ZERO));
}

#[test]
fn the_axes_of_a_turned_model_carry_the_handles() {
    let camera = facing();
    let axes = DMat3::from_rotation_z(FRAC_PI_4);
    let gizmo = configured_gizmo(GizmoMode::Move, axes, GizmoSnap::default());
    let unit = camera.pixel_size_at(DVec3::ZERO, VIEWPORT);
    let drawing = gizmo.drawing(&camera, VIEWPORT, None, &Palette::PRINT);
    let arrow = drawing
        .lines
        .iter()
        .find(|line| line.colour == Axis::X.colour(&Palette::PRINT))
        .unwrap();
    assert_vec(arrow.to, axes.x_axis * 90.0 * unit);
    let tip = screen(axes.x_axis * 60.0 * unit);
    assert_eq!(
        gizmo.hit(&camera, VIEWPORT, tip),
        Some(Handle::Arrow(Axis::X))
    );
    let pointer = between(axes.x_axis * 100.0, axes.x_axis * 200.0, false);
    let by = move_of(drag(&gizmo, Handle::Arrow(Axis::X), pointer));
    assert_vec(by, axes.x_axis * 100.0);
}

#[test]
fn a_turn_is_about_the_turned_axis() {
    let axes = DMat3::from_rotation_x(0.4);
    let gizmo = configured_gizmo(GizmoMode::Turn, axes, GizmoSnap::default());
    let turn = DMat3::from_axis_angle(axes.y_axis, 30.0_f64.to_radians());
    let from = axes.z_axis * 100.0;
    let pointer = between(from, turn * from, false);
    assert_mat(turn_of(drag(&gizmo, Handle::Ring(Axis::Y), pointer)), turn);
}

#[test]
fn a_scale_box_scales_along_the_turned_axis_alone() {
    let axes = DMat3::from_rotation_z(FRAC_PI_4);
    let gizmo = configured_gizmo(GizmoMode::Scale, axes, GizmoSnap::default());
    let pointer = between(axes.x_axis * 100.0, axes.x_axis * 200.0, false);
    let factors = scale_of(drag(&gizmo, Handle::ScaleBox(Axis::X), pointer));
    assert_vec(factors, DVec3::new(2.0, 1.0, 1.0));
}

#[test]
fn move_snaps_to_a_set_step() {
    let snap = GizmoSnap {
        move_step: 25.0,
        ..GizmoSnap::default()
    };
    let gizmo = configured_gizmo(GizmoMode::Move, DMat3::IDENTITY, snap);
    let pointer = between(DVec3::X * 100.0, DVec3::X * 163.0, true);
    let by = move_of(drag(&gizmo, Handle::Arrow(Axis::X), pointer));
    assert_vec(by, DVec3::new(75.0, 0.0, 0.0));
}

#[test]
fn turn_snaps_to_a_set_step() {
    let snap = GizmoSnap {
        turn_step: PI / 6.0,
        ..GizmoSnap::default()
    };
    let gizmo = configured_gizmo(GizmoMode::Turn, DMat3::IDENTITY, snap);
    let turn = DMat3::from_rotation_z(37.0_f64.to_radians());
    let pointer = between(DVec3::X * 100.0, turn * (DVec3::X * 100.0), true);
    let want = DMat3::from_rotation_z(30.0_f64.to_radians());
    assert_mat(turn_of(drag(&gizmo, Handle::Ring(Axis::Z), pointer)), want);
}

#[test]
fn scale_snap_counts_whole_steps_from_one_for_a_step_that_does_not_divide_one() {
    let snap = GizmoSnap {
        scale_step: 0.3,
        ..GizmoSnap::default()
    };
    let gizmo = configured_gizmo(GizmoMode::Scale, DMat3::IDENTITY, snap);
    let scaled = |pixels: f64| {
        let pointer = radial(0.0, pixels, true);
        scale_of(drag(&gizmo, Handle::ScaleCentre, pointer))
    };
    assert_vec(scaled(37.0), DVec3::splat(1.3));
    assert_vec(scaled(10.0), DVec3::ONE);
    assert_vec(scaled(-40.0), DVec3::splat(0.7));
}

/// The gizmo centres of the edge-on tests: on the camera plane x = 0, slightly off it, and well
/// off it.
const EDGE_CENTRES: [DVec3; 3] = [
    DVec3::new(0.0, 0.0, 150.0),
    DVec3::new(100.0, 0.0, 150.0),
    DVec3::new(600.0, -300.0, 150.0),
];

/// The point at angle `angle` on the ring about X of radius `radius` around `c`, measured from
/// the in-plane direction towards the camera.
fn x_ring_point(c: DVec3, radius: f64, angle: f64) -> DVec3 {
    let eye = facing().eye - c;
    let toward = DVec3::new(0.0, eye.y, eye.z).normalize();
    let side = DVec3::X.cross(toward);
    c + (toward * angle.cos() + side * angle.sin()) * radius
}

#[test]
fn the_x_ring_turns_by_the_pointer_movement_at_any_centre() {
    let camera = facing();
    for c in EDGE_CENTRES {
        let gizmo = world_gizmo(GizmoMode::Turn, c);
        let radius = 80.0 * camera.pixel_size_at(c, VIEWPORT);
        let delta = 20.0_f64.to_radians();
        let pointer = between(
            x_ring_point(c, radius, 0.0),
            x_ring_point(c, radius, delta),
            false,
        );
        let got = turn_of(drag(&gizmo, Handle::Ring(Axis::X), pointer));
        let want = DMat3::from_rotation_x(delta);
        let error = (got - want)
            .abs()
            .to_cols_array()
            .iter()
            .fold(0.0, |m, d| d.max(m));
        assert!(error < 0.03, "centre {c}: error {error}");
        assert!(got.y_axis.z > 0.0, "centre {c}: wrong direction");
    }
}

#[test]
fn an_edge_on_ring_turns_more_for_a_longer_pointer_movement() {
    let c = EDGE_CENTRES[0];
    let gizmo = world_gizmo(GizmoMode::Turn, c);
    let radius = 80.0 * facing().pixel_size_at(c, VIEWPORT);
    let turned = |degrees: f64| {
        let pointer = between(
            x_ring_point(c, radius, 0.0),
            x_ring_point(c, radius, degrees.to_radians()),
            false,
        );
        turn_of(drag(&gizmo, Handle::Ring(Axis::X), pointer))
            .y_axis
            .z
            .asin()
    };
    assert!(turned(10.0) > 0.0 && turned(30.0) > turned(10.0));
    assert!(turned(-10.0) < 0.0);
}

#[test]
fn a_plane_square_seen_edge_on_takes_no_press() {
    let camera = facing();
    let c = EDGE_CENTRES[0];
    let gizmo = world_gizmo(GizmoMode::Move, c);
    let unit = camera.pixel_size_at(c, VIEWPORT);
    let corners = [
        c + DVec3::new(0.0, 25.0, 25.0) * unit,
        c + DVec3::new(0.0, 45.0, 45.0) * unit,
        c + DVec3::new(0.0, 35.0, 35.0) * unit,
    ];
    for p in corners {
        let hit = gizmo.hit(&camera, VIEWPORT, screen(p));
        assert_ne!(hit, Some(Handle::Plane(Axis::X)), "{p}");
    }
}

#[test]
fn a_plane_square_that_takes_a_press_moves_in_its_plane() {
    let camera = facing();
    for c in EDGE_CENTRES {
        let gizmo = world_gizmo(GizmoMode::Move, c);
        let unit = camera.pixel_size_at(c, VIEWPORT);
        let inside = c + DVec3::new(0.0, 35.0, 35.0) * unit;
        let hit = gizmo.hit(&camera, VIEWPORT, screen(inside));
        if c.x < 500.0 {
            assert_ne!(hit, Some(Handle::Plane(Axis::X)), "centre {c}");
            continue;
        }
        assert_eq!(hit, Some(Handle::Plane(Axis::X)), "centre {c}");
        let pointer = between(inside, inside + DVec3::new(0.0, 40.0, 20.0), false);
        let moved = move_of(drag(&gizmo, Handle::Plane(Axis::X), pointer));
        assert!(moved.length() > 1.0, "centre {c}");
        assert!(moved.x.abs() < 1e-6, "centre {c}");
    }
}

#[test]
fn a_press_on_the_visible_part_of_the_y_arrow_drags_along_y() {
    let camera = facing();
    for c in EDGE_CENTRES {
        let gizmo = world_gizmo(GizmoMode::Move, c);
        let unit = camera.pixel_size_at(c, VIEWPORT);
        for fraction in [0.2, 0.4, 0.6, 0.8] {
            let on_arrow = c + DVec3::Y * 90.0 * unit * fraction;
            let handle = gizmo.hit(&camera, VIEWPORT, screen(on_arrow));
            assert_eq!(handle, Some(Handle::Arrow(Axis::Y)), "{c} {fraction}");
            let pointer = between(on_arrow, on_arrow + DVec3::Y * 50.0, false);
            let moved = move_of(drag(&gizmo, Handle::Arrow(Axis::Y), pointer));
            assert_vec(moved, DVec3::Y * 50.0);
        }
    }
}

/// Hits and drags every handle that `camera` sees face on, with the gizmo at `centre`. Handles
/// seen edge on or along the view direction are skipped, as the gizmo itself skips them.
fn check_handles(camera: &Camera, centre: DVec3, label: &str) {
    let forward = (camera.target - camera.eye).normalize();
    let unit = camera.pixel_size_at(centre, VIEWPORT);
    let at = |p: DVec3| camera.project(p, VIEWPORT).unwrap();
    let pointer = |from: DVec3, to: DVec3| GizmoPointer {
        from: at(from),
        to: at(to),
        ctrl: false,
    };
    let run =
        |gizmo: &Gizmo, handle: Handle, p: GizmoPointer| gizmo.drag(handle, p, camera, VIEWPORT);
    let mut checked = 0;
    for (axis, d, u, v) in [
        (Axis::X, DVec3::X, DVec3::Y, DVec3::Z),
        (Axis::Y, DVec3::Y, DVec3::Z, DVec3::X),
        (Axis::Z, DVec3::Z, DVec3::X, DVec3::Y),
    ] {
        let along = d.dot(forward).abs();
        let moving = world_gizmo(GizmoMode::Move, centre);
        let turning = world_gizmo(GizmoMode::Turn, centre);
        let scaling = world_gizmo(GizmoMode::Scale, centre);
        if along < 0.95 {
            let hit = moving.hit(camera, VIEWPORT, at(centre + d * 60.0 * unit));
            assert_eq!(hit, Some(Handle::Arrow(axis)), "{label} arrow {axis:?}");
            let moved = run(
                &moving,
                Handle::Arrow(axis),
                pointer(centre + d * 100.0, centre + d * 150.0),
            );
            assert_vec(move_of(moved), d * 50.0);
            let hit = scaling.hit(camera, VIEWPORT, at(centre + d * 90.0 * unit));
            assert_eq!(hit, Some(Handle::ScaleBox(axis)), "{label} box {axis:?}");
            let grown = run(
                &scaling,
                Handle::ScaleBox(axis),
                pointer(centre + d * 100.0, centre + d * 200.0),
            );
            assert_vec(scale_of(grown), DVec3::ONE + axis_unit(axis));
            checked += 2;
        }
        if along > 0.3 {
            let inside = centre + (u + v) * 35.0 * unit;
            let hit = moving.hit(camera, VIEWPORT, at(inside));
            assert_eq!(hit, Some(Handle::Plane(axis)), "{label} plane {axis:?}");
            let by = u * 40.0 + v * 20.0;
            let moved = run(&moving, Handle::Plane(axis), pointer(inside, inside + by));
            assert_vec(move_of(moved), by);
            let on_ring = centre + (u + v).normalize() * 80.0 * unit;
            let hit = turning.hit(camera, VIEWPORT, at(on_ring));
            assert_eq!(hit, Some(Handle::Ring(axis)), "{label} ring {axis:?}");
            let turn = DMat3::from_axis_angle(d, 30.0_f64.to_radians());
            let from = centre + u * 100.0;
            let to = centre + turn * (u * 100.0);
            let turned = run(&turning, Handle::Ring(axis), pointer(from, to));
            let got = turn_of(turned);
            assert!(
                (got - turn).abs().to_cols_array().iter().all(|e| *e < 1e-6),
                "{label} ring {axis:?}"
            );
            checked += 2;
        }
    }
    let scaling = world_gizmo(GizmoMode::Scale, centre);
    let middle = at(centre);
    assert_eq!(
        scaling.hit(camera, VIEWPORT, middle),
        Some(Handle::ScaleCentre),
        "{label} centre"
    );
    let grow = GizmoPointer {
        from: middle,
        to: middle + DVec2::new(0.0, -90.0),
        ctrl: false,
    };
    let result = run(&scaling, Handle::ScaleCentre, grow);
    assert_vec(scale_of(result), DVec3::splat(2.0));
    assert!(checked > 0, "{label}: no handle was checked");
}

#[test]
fn hit_and_drag_under_an_orthographic_camera() {
    let camera = Camera {
        projection: Projection::Orthographic { height: 2000.0 },
        ..Camera::fixed()
    };
    check_handles(&camera, DVec3::ZERO, "orthographic");
}

#[test]
fn hit_and_drag_from_each_side_camera() {
    let centre = DVec3::new(100.0, 150.0, -50.0);
    for side in [
        ViewCamera::Front,
        ViewCamera::Back,
        ViewCamera::Left,
        ViewCamera::Right,
        ViewCamera::Top,
        ViewCamera::Bottom,
    ] {
        let camera = side_camera(side, centre, 400.0, 4.0 / 3.0).unwrap();
        check_handles(&camera, centre, &format!("{side:?}"));
    }
}
