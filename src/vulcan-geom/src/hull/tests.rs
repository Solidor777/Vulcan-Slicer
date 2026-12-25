// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the convex hull and its flat areas.

use std::f64::consts::{PI, TAU};

use glam::{DAffine3, EulerRot};

use super::*;
use crate::placed_bounds;

/// Two bars forming an L, the corners of both.
fn ell() -> Mesh {
    let corners = |x: f32, y: f32| {
        (0..8).map(move |at| {
            let pick = |bit: u32, high: f32| if at & bit != 0 { high } else { 0.0 };
            Vec3::new(pick(1, x), pick(2, y), pick(4, 5.0))
        })
    };
    let vertices = corners(30.0, 10.0).chain(corners(10.0, 30.0)).collect();
    Mesh::new(vertices, Vec::new())
}

/// A sphere of 50,882 corners and 50 mm radius.
fn sphere() -> Mesh {
    let (rings, around) = (160, 318);
    let at = |ring: u32, step: u32| {
        let down = PI * f64::from(ring) / f64::from(rings + 1);
        let turn = TAU * f64::from(step) / f64::from(around);
        let unit = DVec3::new(down.sin() * turn.cos(), down.sin() * turn.sin(), down.cos());
        (unit * 50.0).as_vec3()
    };
    let mut vertices = vec![at(0, 0), at(rings + 1, 0)];
    vertices.extend((1..=rings).flat_map(|ring| (0..around).map(move |step| at(ring, step))));
    Mesh::new(vertices, Vec::new())
}

#[test]
fn the_hull_has_the_box_of_its_mesh() {
    let turned = DAffine3::from_quat(DQuat::from_euler(EulerRot::XYZ, 0.3, 0.3, 0.3));
    for mesh in [ell(), sphere()] {
        let hull = convex_hull(&mesh);
        assert!(!hull.faces.is_empty());
        for placement in [DAffine3::IDENTITY, turned] {
            let of_hull = hull.bounds(&placement).expect("the hull has corners");
            let of_mesh = placed_bounds(&mesh, &placement).expect("the mesh has corners");
            let apart = (of_hull.min - of_mesh.min)
                .abs()
                .max((of_hull.max - of_mesh.max).abs())
                .max_element();
            assert!(apart <= 0.001, "the boxes differ by {apart} mm");
        }
    }
}

#[test]
fn a_wedge_offers_its_faces_and_no_sliver() {
    // A wedge 20 by 15 by 10 mm with one corner cut off by a facet of 1 mm².
    let cut = (2.0 / 3.0_f32.sqrt()).sqrt();
    let corners = [
        [cut, 0.0, 0.0],
        [0.0, cut, 0.0],
        [0.0, 0.0, cut],
        [20.0, 0.0, 0.0],
        [20.0, 15.0, 0.0],
        [0.0, 15.0, 0.0],
        [0.0, 0.0, 10.0],
        [0.0, 15.0, 10.0],
    ];
    let wedge = Mesh::new(corners.map(Vec3::from_array).to_vec(), Vec::new());

    let areas = flat_areas(&convex_hull(&wedge), &DAffine3::IDENTITY);

    assert_eq!(areas.len(), 5);
    assert!(
        areas
            .windows(2)
            .all(|two| two[0].area_mm2 >= two[1].area_mm2)
    );
    // The bottom loses the half square millimetre the cut takes.
    let bottom = (areas.iter())
        .find(|area| area.normal.distance(DVec3::NEG_Z) < 1e-6)
        .expect("the wedge can rest on its bottom");
    assert!((bottom.area_mm2 - (300.0 - f64::from(cut * cut) / 2.0)).abs() < 1e-3);
    for point in &bottom.outline {
        assert!((point.z + 0.1).abs() < 1e-6, "0.1 mm below the bottom");
        assert!(point.x > 0.0 && point.x < 20.0 && point.y > 0.0 && point.y < 15.0);
    }
}
