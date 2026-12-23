// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for corner joining.

use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

fn join(soup: Mesh, workers: usize) -> Joined {
    let pool = Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "join", move |context| {
        join_equal_corners(&soup, context)
    });
    let TaskEnd::Done(Ok(joined)) = task.wait() else {
        panic!("the join was neither cancelled nor broken");
    };
    joined
}

/// A grid of 500 by 200 squares, two triangles each, every triangle with its own corners.
fn soup() -> Mesh {
    let mut vertices = Vec::new();
    for x in 0..500u32 {
        for y in 0..200u32 {
            for [dx, dy] in [[0, 0], [1, 0], [1, 1], [0, 0], [1, 1], [0, 1]] {
                vertices.push(Vec3::new((x + dx) as f32 * 0.1, (y + dy) as f32 * 0.1, 0.0));
            }
        }
    }
    let faces = (0..200_000).map(|face| [0, 1, 2].map(|corner| face * 3 + corner));
    Mesh::new(vertices, faces.collect())
}

#[test]
fn loops_give_the_same_bytes_on_any_worker_count() {
    let one = join(soup(), 1);
    assert_eq!(one.mesh.faces.len(), 200_000);
    assert_eq!(one.mesh.vertices.len(), 501 * 201);
    for workers in [2, 7] {
        let other = join(soup(), workers);
        assert_eq!(other, one);
        assert_eq!(other.mesh.hash(), one.mesh.hash());
    }
}

#[test]
fn a_triangle_with_two_equal_corners_is_left_out() {
    let soup = Mesh::new(
        vec![
            Vec3::new(-0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec3::ZERO,
            Vec3::X,
            Vec3::X,
        ],
        vec![[0, 1, 2], [3, 4, 5]],
    );
    let joined = join(soup, 1);
    assert_eq!(joined.left_out, 1);
    assert_eq!(joined.mesh.faces, vec![[0, 1, 2]]);

    let zeros = Mesh::new(
        vec![Vec3::new(-0.0, 0.0, 0.0), Vec3::X, Vec3::Y, Vec3::ZERO],
        vec![[0, 1, 2], [3, 2, 1]],
    );
    assert_eq!(join(zeros, 1).mesh.vertices.len(), 3);
}
