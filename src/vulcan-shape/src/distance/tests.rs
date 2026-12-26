// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the distance grid.

use std::sync::mpsc;

use glam::{DVec3, Vec3};
use vulcan_task::{Pool, PoolConfig, Queue};

use vulcan_geom::weld::join_equal_corners;

use super::*;

/// Runs `work` on a pool of `workers` and returns what it gave.
fn run<T: Send + 'static>(
    workers: usize,
    work: impl FnOnce(&TaskContext) -> T + Send + 'static,
) -> T {
    let pool = Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    });
    let (sender, receiver) = mpsc::channel();
    let task = pool.submit(Queue::Background, "distance", move |context| {
        sender.send(work(context)).expect("the test waits");
    });
    let value = receiver.recv().expect("the work returns");
    drop(task);
    value
}

/// A ball of `radius` around the origin: an octahedron, its triangles split `splits` times and
/// every corner pushed out to the ball.
fn ball(radius: f32, splits: u32) -> Mesh {
    let mut triangles = Vec::new();
    for x in [Vec3::X, -Vec3::X] {
        for y in [Vec3::Y, -Vec3::Y] {
            for z in [Vec3::Z, -Vec3::Z] {
                let outward = x.cross(y).dot(z) > 0.0;
                triangles.push(if outward { [x, y, z] } else { [y, x, z] });
            }
        }
    }
    for _ in 0..splits {
        triangles = triangles
            .iter()
            .flat_map(|&[a, b, c]| {
                let [ab, bc, ca] = [a + b, b + c, c + a].map(Vec3::normalize);
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    let corners: Vec<Vec3> = triangles.iter().flatten().map(|&at| at * radius).collect();
    let faces = (0..triangles.len() as u32)
        .map(|face| [3 * face, 3 * face + 1, 3 * face + 2])
        .collect();
    let mesh = Mesh::new(corners, faces);
    run(1, move |task| join_equal_corners(&mesh, task))
        .expect("not cancelled")
        .mesh
}

/// The box from `min` to `max`.
fn cuboid(min: Vec3, max: Vec3) -> Mesh {
    let corners = (0..8)
        .map(|i| {
            let pick = |bit: u32, low: f32, high: f32| if i >> bit & 1 == 1 { high } else { low };
            Vec3::new(
                pick(0, min.x, max.x),
                pick(1, min.y, max.y),
                pick(2, min.z, max.z),
            )
        })
        .collect();
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let faces = sides
        .iter()
        .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
        .collect();
    Mesh::new(corners, faces)
}

#[test]
fn the_surface_at_a_distance_is_that_far_away() {
    let ball = ball(10.0, 6);
    let surface = run(3, move |task| {
        let grid = DistanceGrid::of(&[&ball], DVec3::ONE, 0.2, 2.5, task).expect("not cancelled");
        grid.surface(-2.0, task).expect("not cancelled")
    });
    assert!(!surface.is_empty());
    for corner in &surface.vertices {
        assert!((corner.length() - 8.0).abs() < 0.1, "{corner}");
    }
}

#[test]
fn a_distance_forty_cells_from_the_surface_is_right_on_both_sides() {
    let ball = ball(5.0, 5);
    let [outer, inner] = run(3, move |task| {
        let grid = DistanceGrid::of(&[&ball], DVec3::ONE, 0.1, 4.2, task).expect("not cancelled");
        [4.0f32, -4.0].map(|level| {
            let at = grid.at(Vec3::new(5.0 + level, 0.0, 0.0));
            let surface = grid.surface(level.into(), task).expect("not cancelled");
            (level, at, surface)
        })
    });
    for (level, at, surface) in [outer, inner] {
        assert!((at - level).abs() < 0.05, "{level}: {at}");
        assert!(!surface.is_empty());
        for corner in &surface.vertices {
            let off = corner.length() - (5.0 + level);
            assert!(off.abs() < 0.05, "{level}: {corner}");
        }
    }
}

#[test]
fn overlapping_boxes_are_one_solid_and_a_hollow_stays() {
    let left = cuboid(Vec3::ZERO, Vec3::splat(10.0));
    let right = cuboid(Vec3::new(6.0, 0.0, 0.0), Vec3::new(16.0, 10.0, 10.0));
    let mut hollow = cuboid(Vec3::splat(1.0), Vec3::splat(4.0));
    for face in &mut hollow.faces {
        face.swap(1, 2);
    }
    let [inside, overlap, hollowed] = run(3, move |task| {
        let meshes = [&left, &right, &hollow];
        let grid = DistanceGrid::of(&meshes, DVec3::ONE, 0.25, 2.0, task).expect("not cancelled");
        [
            Vec3::new(5.0, 8.0, 8.0),
            Vec3::new(8.0, 5.0, 5.0),
            Vec3::splat(2.5),
        ]
        .map(|point| grid.at(point))
    });
    assert!(inside < 0.0, "{inside}");
    assert!(overlap < 0.0, "{overlap}");
    assert!(hollowed > 0.0, "{hollowed}");
}

#[test]
fn one_and_eight_workers_give_the_same_surface() {
    let [one, eight] = [1, 8].map(|workers| {
        run(workers, |task| {
            let ball = ball(6.0, 5);
            let block = cuboid(Vec3::ZERO, Vec3::splat(8.0));
            let grid = DistanceGrid::of(&[&ball, &block], DVec3::ONE, 0.25, 2.0, task)
                .expect("not cancelled");
            grid.surface(-1.0, task).expect("not cancelled").hash()
        })
    });
    assert_eq!(one, eight);
}

#[test]
fn a_grid_that_is_too_large_takes_larger_cells() {
    let block = cuboid(Vec3::ZERO, Vec3::splat(300.0));
    assert!(fitting_cell(&block, 0.02, 2.0) > 0.02);
}

#[test]
fn a_grid_for_a_depth_gives_the_same_surface_there() {
    run(6, |task| {
        let ball = ball(9.0, 5);
        // A depth of many cells and one of few, which leave out points near the surface.
        for (cell, depth) in [(0.2, 2.1), (0.1, 0.35)] {
            let whole = DistanceGrid::of(&[&ball], DVec3::ONE, cell, depth, task).expect("a grid");
            let deep = DistanceGrid::of_depth(&[&ball], DVec3::ONE, cell, depth, task);
            let [whole, deep] = [whole, deep.expect("a grid")]
                .map(|grid| grid.surface(-depth, task).expect("not cancelled").hash());
            assert_eq!(whole, deep);
        }
    });
}
