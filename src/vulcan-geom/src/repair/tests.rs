// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for mesh repair.

use glam::Vec3;
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::weld::join_equal_corners;

fn run(mesh: Mesh, fill_holes: bool, workers: usize) -> Result<Repaired, RepairError> {
    let pool = Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    });
    let settings = RepairSettings {
        join_distance_mm: 0.01,
        fill_holes,
    };
    let task = pool.submit(Queue::Background, "repair", move |context| {
        repair(&mesh, &settings, context)
    });
    let TaskEnd::Done(ended) = task.wait() else {
        panic!("the repair was neither cancelled nor broken");
    };
    ended
}

/// The twelve triangles of a box from `min` to `max`, wound outwards, as a soup: each triangle
/// has its own corners.
fn cuboid(min: Vec3, max: Vec3) -> Vec<[Vec3; 3]> {
    let corner = |at: usize| {
        Vec3::new(
            if at & 1 == 0 { min.x } else { max.x },
            if at & 2 == 0 { min.y } else { max.y },
            if at & 4 == 0 { min.z } else { max.z },
        )
    };
    [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .into_iter()
    .flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]])
    .map(|face| face.map(corner))
    .collect()
}

fn soup(triangles: &[[Vec3; 3]]) -> Mesh {
    let vertices = triangles.concat();
    let faces = (0..triangles.len() as u32).map(|face| [0, 1, 2].map(|corner| face * 3 + corner));
    Mesh::new(vertices, faces.collect())
}

/// The volume a closed mesh encloses, mm³.
fn volume(mesh: &Mesh) -> f64 {
    (0..mesh.faces.len())
        .map(|face| {
            let [a, b, c] = mesh.corners(face).map(|corner| corner.as_dvec3());
            a.dot(b.cross(c)) / 6.0
        })
        .sum()
}

/// A 10 mm box with one triangle missing, one double, one flipped, and the corners of its last
/// side standing 0.005 mm apart from those of the sides next to it.
fn broken_cube(at: Vec3) -> Vec<[Vec3; 3]> {
    let mut triangles = cuboid(at, at + Vec3::splat(10.0));
    for triangle in &mut triangles[10..] {
        *triangle = triangle.map(|corner| corner + Vec3::new(0.0, 0.005, 0.0));
    }
    triangles[4].swap(1, 2);
    triangles.push(triangles[6]);
    triangles.remove(2);
    triangles
}

fn assert_closed_with_volume(mesh: &Mesh, expected: f64) {
    let enclosed = volume(mesh);
    assert!(
        (enclosed - expected).abs() < 0.1,
        "expected {expected} mm³, got {enclosed}"
    );
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let mesh = mesh.clone();
    let task = pool.submit(Queue::Background, "open edges", move |context| {
        open_edges(&mesh, context)
    });
    assert_eq!(task.wait(), TaskEnd::Done(Ok(Vec::new())));
}

#[test]
fn a_broken_cube_comes_out_closed() {
    let repaired = run(soup(&broken_cube(Vec3::ZERO)), true, 2).expect("it can be closed");

    assert_closed_with_volume(&repaired.mesh, 1000.0);
    assert_eq!(repaired.holes_filled, 1);
    assert_eq!(repaired.faces_dropped, 1);
    assert_eq!(repaired.mesh.vertices.len(), 8);
}

#[test]
fn a_hollow_box_keeps_its_cavity() {
    let mut triangles = cuboid(Vec3::ZERO, Vec3::splat(20.0));
    let mut cavity = cuboid(Vec3::splat(5.0), Vec3::splat(15.0));
    for triangle in &mut cavity {
        triangle.swap(1, 2);
    }
    triangles.extend(cavity);

    let repaired = run(soup(&triangles), true, 2).expect("it is closed");

    assert_closed_with_volume(&repaired.mesh, 7000.0);
}

#[test]
fn two_boxes_touching_along_one_edge_keep_both_volumes() {
    let mut triangles = cuboid(Vec3::ZERO, Vec3::splat(10.0));
    let mut other = cuboid(Vec3::new(10.0, 10.0, 0.0), Vec3::new(20.0, 20.0, 10.0));
    // Inside out, so that the box is only right if it is told apart from its neighbour.
    for triangle in &mut other {
        triangle.swap(1, 2);
    }
    triangles.extend(other);

    let repaired = run(soup(&triangles), true, 2).expect("it is closed");

    assert_closed_with_volume(&repaired.mesh, 2000.0);
    assert_eq!(repaired.shells_turned, 1);
}

#[test]
fn an_open_sheet_is_refused_with_its_edges() {
    let sheet = Mesh::new(
        vec![
            Vec3::ZERO,
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(10.0, 10.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    );

    let ended = run(sheet, false, 2);

    let Err(RepairError::StillOpen { edges }) = ended else {
        panic!("an open sheet was accepted: {ended:?}");
    };
    assert_eq!(edges.len(), 4);
}

#[test]
fn repair_keeps_the_number_of_each_face() {
    // Two triangles a side, numbered from 1 side by side.
    let mut triangles = cuboid(Vec3::ZERO, Vec3::splat(10.0));
    triangles[7][0] += Vec3::new(0.005, 0.0, 0.0);
    triangles.remove(2);
    let numbers = [1, 1, 2, 3, 3, 4, 4, 5, 5, 6, 6];
    let broken = soup(&triangles).with_origins(numbers.to_vec());

    let repaired = run(broken, true, 2).expect("it can be closed");

    assert_eq!(repaired.holes_filled, 1);
    assert_eq!(repaired.mesh.faces.len(), 12);
    for face in 0..repaired.mesh.faces.len() {
        // The side all three corners of the face lie on, told apart to within the split.
        let corners = repaired.mesh.corners(face);
        let side = [
            (2, 0.0),
            (2, 10.0),
            (1, 0.0),
            (1, 10.0),
            (0, 0.0),
            (0, 10.0),
        ]
        .iter()
        .position(|&(axis, at)| {
            corners
                .iter()
                .all(|corner: &Vec3| (corner[axis] - at).abs() < 0.01)
        })
        .expect("every face lies on a side");
        assert_eq!(repaired.mesh.origin(face), side as u32 + 1, "face {face}");
        assert_eq!(numbers[repaired.from[face] as usize], side as u32 + 1);
    }
}

#[test]
fn a_box_with_a_hollow_counts_one_cavity() {
    let mut triangles = cuboid(Vec3::ZERO, Vec3::splat(20.0));
    let mut cavity = cuboid(Vec3::splat(5.0), Vec3::splat(15.0));
    for triangle in &mut cavity {
        triangle.swap(1, 2);
    }
    triangles.extend(cavity);
    let mesh = soup(&triangles);

    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "flaws", move |context| {
        flaws(&join_equal_corners(&mesh, context)?.mesh, context)
    });

    assert_eq!(
        task.wait(),
        TaskEnd::Done(Ok(Flaws {
            open_edges: 0,
            inward_shells: 0,
            cavities: 1,
        }))
    );
}

/// Repairs `triangles` and checks that no triangle is gone and that every shell is closed by
/// itself, which also leaves no edge open.
fn assert_repaired_whole(triangles: &[[Vec3; 3]], workers: usize) -> Repaired {
    let repaired = run(soup(triangles), true, workers).expect("it is closed");
    assert_eq!(repaired.mesh.faces.len(), triangles.len());

    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let mesh = repaired.mesh.clone();
    let task = pool.submit(Queue::Background, "shells", move |context| {
        let shells = Shells::of(&mesh, context)?;
        (0..shells.closed.len() as u32)
            .map(|shell| {
                let faces = mesh.faces.iter().zip(&shells.of_face);
                let own = faces.filter(|&(_, &of)| of == shell).map(|(&face, _)| face);
                open_edges(&Mesh::new(mesh.vertices.clone(), own.collect()), context)
            })
            .collect::<Result<Vec<_>, Cancelled>>()
    });
    let TaskEnd::Done(Ok(open)) = task.wait() else {
        panic!("the shells were not told apart");
    };
    assert!(open.iter().all(Vec::is_empty), "{open:?}");
    repaired
}

#[test]
fn a_surface_running_twice_over_a_triangle_keeps_both() {
    let [a, b, c] = [
        Vec3::ZERO,
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(0.0, 10.0, 0.0),
    ];
    let [p, q, r] = [
        Vec3::new(5.0, 1.0, 6.0),
        Vec3::new(1.0, 5.0, 8.0),
        Vec3::new(3.0, 3.0, 10.0),
    ];
    // Joining brings the second triangle onto the first.
    let near = Vec3::new(0.0, 0.0, 0.005);
    // One disk whose rim goes twice round the triangle, so that both lie against it.
    let triangles = [
        [a, c, b],
        [a + near, c + near, b + near],
        [a, b, p],
        [b, c, p],
        [p, c, q],
        [c, a, q],
        [a, b, q],
        [q, b, r],
        [b, c, r],
        [c, a, r],
        [r, a, p],
        [p, q, r],
    ];

    assert_repaired_whole(&triangles, 2);
}

#[test]
fn two_bodies_with_a_face_in_common_keep_both() {
    let [a, b, c] = [
        Vec3::ZERO,
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(0.0, 10.0, 0.0),
    ];
    // Two tetrahedra on one base, one twice as high as the other.
    let triangles: Vec<[Vec3; 3]> = [10.0, 20.0]
        .into_iter()
        .flat_map(|height| {
            let top = Vec3::new(0.0, 0.0, height);
            [[a, c, b], [a, b, top], [b, c, top], [c, a, top]]
        })
        .collect();

    let one = assert_repaired_whole(&triangles, 1);
    let eight = assert_repaired_whole(&triangles, 8);

    assert_closed_with_volume(&one.mesh, 500.0);
    assert_eq!(eight.mesh.hash(), one.mesh.hash());
}

#[test]
fn the_result_is_the_same_on_1_and_7_workers() {
    // Enough boxes that every parallel loop has several pieces.
    let triangles: Vec<[Vec3; 3]> = (0..1000u16)
        .flat_map(|at| {
            let spot = Vec3::new(f32::from(at % 40), f32::from(at / 40), 0.0);
            broken_cube(spot * 15.0)
        })
        .collect();

    let one = run(soup(&triangles), true, 1).expect("it can be closed");
    let seven = run(soup(&triangles), true, 7).expect("it can be closed");

    assert_eq!(one.holes_filled, 1000);
    assert_eq!(seven.mesh.hash(), one.mesh.hash());
}
