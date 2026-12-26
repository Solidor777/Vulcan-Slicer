// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for making a cutter larger.

use glam::{DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::repair::open_edges;
use vulcan_geom::surface::SurfaceTree;

use super::grid::kept_mm;
use super::*;
use crate::solid::crosses;
use crate::solid::tests::{cuboid, run};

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

/// The next number from 0 to 1 of the sequence that `state` is in (Marsaglia, "Xorshift RNGs",
/// 2003).
fn random(state: &mut u64) -> f64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as f64 / (1_u64 << 53) as f64
}

/// Points spread over the surface of `mesh` by area, the same on every run.
fn samples(mesh: &Mesh, count: usize) -> Vec<DVec3> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut random = move || random(&mut state);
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
fn the_larger_cutter_from_the_grid_is_as_far_as_asked() {
    run(|task| {
        let near = peg().bounds().expect("corners");
        let near = Box3 {
            min: near.min - DVec3::splat(0.2),
            max: near.max + DVec3::splat(0.2),
        };
        let larger = from_grid(1, &[&peg()], DVec3::ONE, 0.2, &near, task).expect("a solid");
        let over_mm = larger.over_mm;
        assert!(over_mm > 0.0 && over_mm <= 0.03, "{over_mm}");
        keeps_the_gap(&larger.solid.mesh().0, task);
    });
}

#[test]
fn cells_too_large_for_the_distance_make_the_cutter_larger() {
    assert_eq!(kept_mm(0.2, 0.05), 0.2);
    assert_eq!(kept_mm(0.05, 0.03), 0.05);
    assert!((kept_mm(0.05, 0.072) - 0.108).abs() < 1e-12);
}

#[test]
fn the_larger_cutter_is_as_far_as_asked() {
    let (mesh, over_mm) = run(|task| {
        let cutter = Solid::of(0, &[&peg()], task).expect("closed");
        let larger = exact(1, &cutter, 0.2, task).expect("a solid");
        (larger.solid.mesh().0, larger.over_mm)
    });
    assert!((over_mm - 0.023).abs() < 5e-4, "{over_mm}");

    run(move |task| keeps_the_gap(&mesh, task));
}

#[test]
fn a_hole_from_the_grid_cutter_is_right() {
    run(|task| {
        // The upright arm of the peg sticks out of the top of the block.
        let (min, max) = (DVec3::new(-3.0, -3.0, -3.0), DVec3::new(13.0, 7.0, 9.0));
        let near = Box3 {
            min: min - DVec3::splat(0.2),
            max: max + DVec3::splat(0.2),
        };
        let larger = from_grid(1, &[&peg()], DVec3::ONE, 0.2, &near, task).expect("a solid");
        let half = ((max - min) / 2.0).as_vec3();
        let block = cuboid(
            ((min + max) / 2.0).as_vec3(),
            [Vec3::X * half.x, Vec3::Y * half.y, Vec3::Z * half.z],
        );
        let block = Solid::of_closed(0, &block, task).expect("closed");
        let holed = block.subtract(&larger.solid, task).expect("a solid");
        let (mesh, from) = holed.mesh();

        assert!(open_edges(&mesh, task).expect("not cancelled").is_empty());
        assert!(!crosses(&mesh, &Box3 { min, max }, task).expect("not cancelled"));

        let peg = peg();
        let tree = SurfaceTree::new(&peg, task).expect("not cancelled");
        let distance = |point| {
            let hit = tree.nearest(&peg, point, 100.0, None, None);
            hit.expect("the peg is near").distance_mm
        };
        let faces = mesh.faces.iter().zip(&from);
        let hole = faces.filter(|(_, from)| from.is_some_and(|from| from.solid == 1));
        let hole = Mesh::new(mesh.vertices.clone(), hole.map(|(&face, _)| face).collect());
        for point in samples(&hole, 5_000) {
            let off = distance(point);
            assert!(
                (0.2 - 1e-5..=0.2 + larger.over_mm).contains(&off),
                "{point} is {off} mm off, told {}",
                larger.over_mm
            );
        }

        // The volume of the block that is outside the peg and further than asked from it.
        let inside = |point: DVec3| {
            let under = point.x < 10.0 && point.z < 4.0;
            let arm = point.x < 4.0 && point.z < 12.0 - point.x;
            (0.0..4.0).contains(&point.y) && point.x > 0.0 && point.z > 0.0 && (under || arm)
        };
        const POINTS: usize = 100_000;
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let kept = (0..POINTS)
            .filter(|_| {
                let share = [(); 3].map(|()| random(&mut state));
                let point = min + (max - min) * DVec3::from_array(share);
                !inside(point) && distance(point) > 0.2
            })
            .count();
        let size = max - min;
        let counted = size.x * size.y * size.z * kept as f64 / POINTS as f64;
        let volume = holed.volume_mm3();
        assert!(
            (volume - counted).abs() < 0.005 * counted,
            "{volume}, counted {counted}"
        );
    });
}

/// Checks that samples of `mesh` are 0.2 to 0.23 mm from the peg, and that they reach a corner, the
/// slope, a floor and a ceiling.
fn keeps_the_gap(mesh: &Mesh, task: &TaskContext) {
    let peg = peg();
    let tree = SurfaceTree::new(&peg, task).expect("not cancelled");
    let (mut corner, mut slope, mut floor, mut ceiling) = (false, false, false, false);
    for point in samples(mesh, 5_000) {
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
