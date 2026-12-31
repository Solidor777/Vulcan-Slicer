// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the volume and the middle of the weight.

use glam::{DQuat, Vec3};

use super::*;

/// Adds the box from `min` to `max` to `mesh`, facing outwards, or inwards as the wall of a
/// hollow does.
fn add_box(mesh: &mut Mesh, min: Vec3, max: Vec3, inwards: bool) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend((0..8).map(|at: u32| {
        let pick = Vec3::new((at & 1) as f32, (at >> 1 & 1) as f32, (at >> 2) as f32);
        min + pick * (max - min)
    }));
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    mesh.faces.extend(
        sides
            .into_iter()
            .flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]])
            .map(|[a, b, c]| if inwards { [a, c, b] } else { [a, b, c] })
            .map(|face| face.map(|corner| base + corner)),
    );
}

#[test]
fn a_box_has_its_volume_and_middle() {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, Vec3::splat(1.0), Vec3::new(3.0, 4.0, 5.0), false);
    let placement = DAffine3::from_scale_rotation_translation(
        DVec3::splat(2.0),
        DQuat::from_rotation_z(30.0_f64.to_radians()),
        DVec3::new(10.0, -5.0, 3.0),
    );
    let found = mass(&mesh, &placement);
    assert!((found.volume_mm3 - 24.0 * 8.0).abs() < 1e-9, "{found:?}");
    let middle = placement.transform_point3(DVec3::new(2.0, 2.5, 3.0));
    assert!(found.middle.distance(middle) < 1e-9, "{found:?}");
}

#[test]
fn a_hollow_is_not_weighed() {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, Vec3::ZERO, Vec3::splat(10.0), false);
    // The hollow lies towards one side, so that the weight lies towards the other.
    add_box(&mut mesh, Vec3::splat(1.0), Vec3::new(5.0, 9.0, 9.0), true);
    let found = mass(&mesh, &DAffine3::IDENTITY);
    assert!(
        (found.volume_mm3 - (1000.0 - 256.0)).abs() < 1e-9,
        "{found:?}"
    );
    let x = (1000.0 * 5.0 - 256.0 * 3.0) / 744.0;
    assert!(
        found.middle.distance(DVec3::new(x, 5.0, 5.0)) < 1e-9,
        "{found:?}"
    );
}
