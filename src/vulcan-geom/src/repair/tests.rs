// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for mesh repair.

use glam::Vec3;
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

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
