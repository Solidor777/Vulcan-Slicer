// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for solids and their booleans.

use std::sync::mpsc;

use vulcan_task::{Pool, PoolConfig, Queue};

use super::*;

fn pool() -> Pool {
    Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    })
}

/// Runs `work` as a task and returns what it gave.
fn run<T: Send + 'static>(work: impl FnOnce(&TaskContext) -> T + Send + 'static) -> T {
    let (sender, receiver) = mpsc::channel();
    let task = pool().submit(Queue::Background, "solid", move |context| {
        sender.send(work(context)).expect("the test waits");
    });
    let value = receiver.recv().expect("the work returns");
    drop(task);
    value
}

/// The box with the given centre and half edges, which form a right-handed set.
fn cuboid(centre: Vec3, [u, v, w]: [Vec3; 3]) -> Mesh {
    let corners = (0..8)
        .map(|i| {
            let side = |bit: u32| if i >> bit & 1 == 1 { 1.0 } else { -1.0 };
            centre + u * side(0) + v * side(1) + w * side(2)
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
fn a_peg_leaves_its_hole_and_each_face_names_its_source() {
    let cube = cuboid(Vec3::ZERO, [Vec3::X * 10.0, Vec3::Y * 10.0, Vec3::Z * 10.0]);
    let (sin, cos) = 0.3f32.sin_cos();
    let peg = cuboid(
        Vec3::ZERO,
        [
            Vec3::new(cos, sin, 0.0) * 3.0,
            Vec3::new(-sin, cos, 0.0) * 3.0,
            Vec3::Z * 15.0,
        ],
    );
    let inputs = [cube.clone(), peg.clone()];
    let (volume, mesh, from) = run(move |task| {
        let cube = Solid::of_closed(0, &cube, task).expect("closed");
        let peg = Solid::of_closed(1, &peg, task).expect("closed");
        let holed = cube.subtract(&peg, task).expect("a solid");
        let (mesh, from) = holed.mesh();
        (holed.volume_mm3(), mesh, from)
    });

    let expected = 20.0 * 20.0 * 20.0 - 6.0 * 6.0 * 20.0;
    assert!((volume - expected).abs() < 1e-3, "{volume}");
    assert_eq!(from.len(), mesh.faces.len());
    for (face, from) in from.iter().enumerate() {
        let from = from.expect("every face comes from an input");
        assert_eq!(from.body, 0);
        let [a, b, c] = inputs[from.solid as usize]
            .corners(from.face as usize)
            .map(|corner| corner.as_dvec3());
        let normal = (b - a).cross(c - a).normalize();
        for corner in mesh.corners(face) {
            let off = normal.dot(corner.as_dvec3() - a).abs();
            assert!(off < 1e-4, "face {face} is {off} mm off {from:?}");
        }
    }
    for solid in [0, 1] {
        assert!(from.iter().flatten().any(|from| from.solid == solid));
    }
}

/// A point given in 1024ths of a millimetre.
fn point(x: i32, y: i32, z: i32) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32) / 1024.0
}

/// A cylinder of 64 sides around the Z axis, radius 5 mm, from -6 to 6 mm.
fn cylinder() -> Mesh {
    // 5120 times the cosine of each sixteenth of a quarter turn, rounded.
    const QUARTER: [i32; 17] = [
        5120, 5095, 5022, 4900, 4730, 4515, 4257, 3958, 3620, 3248, 2845, 2414, 1959, 1486, 999,
        502, 0,
    ];
    let quarter = (0..16).map(|i| (QUARTER[i], QUARTER[16 - i]));
    let mut ring: Vec<(i32, i32)> = quarter.collect();
    for i in 0..48 {
        let (x, y) = ring[i];
        ring.push((-y, x));
    }
    let corners = [-6144, 6144]
        .iter()
        .flat_map(|&z| ring.iter().map(move |&(x, y)| point(x, y, z)))
        .collect();
    let n = ring.len() as u32;
    let caps = (1..n - 1).flat_map(|i| [[0, i + 1, i], [n, n + i, n + i + 1]]);
    let sides = (0..n).flat_map(|i| {
        let j = (i + 1) % n;
        [[i, j, n + j], [i, n + j, n + i]]
    });
    Mesh::new(corners, caps.chain(sides).collect())
}

#[test]
fn a_fixed_boolean_gives_the_same_bytes_on_every_system() {
    // The half edges are 3 mm long and square to each other, turned against all three axes.
    let cube = cuboid(
        point(4096, 1024, 5120),
        [
            point(-1024, -2048, -2048),
            point(2048, 1024, -2048),
            point(2048, -2048, 1024),
        ],
    );
    let hash = run(move |task| {
        let cylinder = Solid::of_closed(0, &cylinder(), task).expect("closed");
        let cube = Solid::of_closed(1, &cube, task).expect("closed");
        let cut = cylinder.subtract(&cube, task).expect("a solid");
        cut.mesh().0.hash()
    });
    assert_eq!(
        hash.to_hex().as_str(),
        "9147f70f7394e0a520f4be810d5dc44cf41bdccb6d509c8991452b496bfc31bb"
    );
}

#[test]
fn a_cancelled_boolean_stops() {
    let (ready, built) = mpsc::channel();
    let (go, cancelled) = mpsc::channel::<()>();
    let (sender, result) = mpsc::channel();
    let task = pool().submit(Queue::Background, "solid", move |context| {
        let solid = Solid::of_closed(0, &cylinder(), context).expect("closed");
        ready.send(()).expect("the test waits");
        cancelled.recv().expect("the test cancels");
        let end = solid.subtract(&solid, context).map(|_| ());
        sender.send(end).expect("the test waits");
    });
    built.recv().expect("the solid is built");
    task.cancel();
    go.send(()).expect("the task waits");
    assert_eq!(result.recv(), Ok(Err(ShapeError::Cancelled)));
}
