// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the slab under the feet and the walls.

use glam::Vec2;
use vulcan_geom::repair::open_edges;
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext, TaskEnd};

use super::*;
use crate::placed::{Clearances, ModelParts};
use crate::set::Braces;

/// Runs `work` on a worker.
fn on_worker<T: Send + 'static>(work: impl FnOnce(&TaskContext) -> T + Send + 'static) -> T {
    let pool = Pool::new(PoolConfig {
        workers: 3,
        screen_workers: 0,
    });
    match pool.submit(Queue::Background, "test", work).wait() {
        TaskEnd::Done(done) => done,
        _ => panic!("the work did not finish"),
    }
}

/// Whether a face of the top of `mesh`, at `height_mm`, lies over `point`.
fn covers(mesh: &Mesh, height_mm: f32, point: Vec2) -> bool {
    mesh.faces.iter().any(|face| {
        let corners = face.map(|corner| mesh.vertices[corner as usize]);
        if corners.iter().any(|corner| corner.z != height_mm) {
            return false;
        }
        let [a, b, c] = corners.map(Vec3::truncate);
        [(a, b), (b, c), (c, a)]
            .into_iter()
            .all(|(from, to)| (to - from).perp_dot(point - from) >= -1e-4)
    })
}

#[test]
fn the_raft_takes_walls_in() {
    let thickness_mm = 1.0;
    let wall = Wall {
        from: Vec2::new(0.0, 0.0),
        to: Vec2::new(20.0, 8.0),
        half_mm: 3.0,
    };
    for slab in [Raft::Plate { thickness_mm }, Raft::Strips { thickness_mm }] {
        let (mesh, open) = on_worker(move |task| {
            let model = ModelParts {
                parts: Vec::new(),
                frame: glam::DAffine3::IDENTITY,
            };
            let clearances = Clearances::default();
            let placed = Placed::new(&model, &clearances);
            let base = Base {
                lift_mm: 5.0,
                raft: slab,
                braces: Braces::None,
                on_model: true,
            };
            let mesh = raft(&[], &[wall], &placed, None, &base, task)
                .expect("not cancelled")
                .expect("a raft");
            let open = open_edges(&mesh, task).expect("not cancelled").len();
            (mesh, open)
        });
        assert_eq!(open, 0, "{slab:?}");
        let [one, two, three, four] = corners(wall);
        for point in [one, two, three, four, one.midpoint(three)] {
            assert!(covers(&mesh, thickness_mm, point), "{slab:?} {point}");
        }
    }
}
