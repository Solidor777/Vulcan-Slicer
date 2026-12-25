// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for making a cutter larger.

use glam::{DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceTree;

use super::*;
use crate::solid::tests::run;

/// An L-shaped peg, 4 mm thick along y, whose upright arm ends in a slope.
fn peg() -> Mesh {
    // The outline in x and z, counter-clockwise seen from -y.
    const OUTLINE: [[f32; 2]; 6] = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [4.0, 4.0],
        [4.0, 8.0],
        [0.0, 12.0],
    ];
    let corners = [0.0, 4.0]
        .iter()
        .flat_map(|&y| OUTLINE.map(|[x, z]| Vec3::new(x, y, z)))
        .collect();
    let n = OUTLINE.len() as u32;
    // The corner at the inner angle sees every other, so the caps fan out from it.
    let caps = [4, 5, 0, 1].into_iter().flat_map(|i| {
        let j = (i + 1) % n;
        [[3, i, j], [n + 3, n + j, n + i]]
    });
    let sides = (0..n).flat_map(|i| {
        let j = (i + 1) % n;
        [[i, n + i, n + j], [i, n + j, j]]
    });
    Mesh::new(corners, caps.chain(sides).collect())
}

/// Points spread over the surface of `mesh` by area, the same on every run.
fn samples(mesh: &Mesh, count: usize) -> Vec<DVec3> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    // Marsaglia, "Xorshift RNGs", 2003.
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    let corners = |face| mesh.corners(face).map(|corner| corner.as_dvec3());
    let mut reached = 0.0;
    let areas: Vec<f64> = (0..mesh.faces.len())
        .map(|face| {
            let [a, b, c] = corners(face);
            reached += (b - a).cross(c - a).length();
            reached
        })
        .collect();
    (0..count)
        .map(|_| {
            let at = random() * reached;
            let [a, b, c] = corners(areas.partition_point(|&area| area <= at));
            let (side, along) = (random().sqrt(), random());
            a.lerp(b.lerp(c, along), side)
        })
        .collect()
}

#[test]
fn the_larger_cutter_is_as_far_as_asked() {
    let (mesh, over_mm) = run(|task| {
        let cutter = Solid::of(0, &[&peg()], task).expect("closed");
        let larger = exact(1, &cutter, 0.2, task).expect("a solid");
        (larger.solid.mesh().0, larger.over_mm)
    });
    assert!((over_mm - 0.023).abs() < 5e-4, "{over_mm}");

    let peg = peg();
    let tree = run(|task| SurfaceTree::new(&self::peg(), task).expect("not cancelled"));
    let (mut corner, mut slope, mut floor, mut ceiling) = (false, false, false, false);
    for point in samples(&mesh, 5_000) {
        let near = tree
            .nearest(&peg, point, 1.0, None, None)
            .expect("the peg is near");
        let off = near.distance_mm;
        assert!(
            (0.2 - 1e-5..=0.23).contains(&off),
            "{point} is {off} mm off"
        );
        corner |= peg
            .vertices
            .iter()
            .any(|vertex| vertex.as_dvec3().distance(near.at) < 1e-4);
        // Straight out from a face, not round one of its edges.
        if (point - near.at).normalize().dot(near.normal) > 0.999 {
            slope |= near.normal.x > 0.5 && near.normal.z > 0.5;
            floor |= near.normal.z < -0.999;
            ceiling |= near.normal.z > 0.999;
        }
    }
    assert!(
        corner && slope && floor && ceiling,
        "corner {corner}, slope {slope}, floor {floor}, ceiling {ceiling}"
    );
}
