// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for finding a place again.

use glam::{DVec3, Vec3};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

/// A cube 10 mm wide and deep from the origin up to `top_mm`, its +X face numbered 7.
fn cube(top_mm: f32) -> Mesh {
    let vertices = (0..8)
        .map(|i: u32| {
            let size = Vec3::new(10.0, 10.0, top_mm);
            Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) * size
        })
        .collect();
    let faces = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    Mesh::new(vertices, faces).with_origins(vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 7])
}

fn found(mesh: &Mesh, spot: Spot) -> Option<Found> {
    let mesh = mesh.clone();
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "test", move |task| {
        SurfaceTree::new(&mesh, task).map(|tree| {
            let surface = Surface {
                mesh: &mesh,
                tree: &tree,
            };
            find(&[surface], &spot, DVec3::ONE)
        })
    });
    match task.wait() {
        TaskEnd::Done(Ok(found)) => found,
        _ => panic!("the search did not finish"),
    }
}

#[test]
fn a_place_is_looked_for_only_on_its_own_surface() {
    let mesh = cube(10.0);
    let on_top = Spot {
        at: DVec3::new(9.8, 5.0, 10.0),
        facing: DVec3::Z,
        origin: 0,
    };
    assert_eq!(state(found(&mesh, on_top).as_ref()), AnchorState::Held);

    // The nearest face that looks along +X is 0.2 mm away and has number 7.
    let on_side = |origin| Spot {
        facing: DVec3::X,
        origin,
        ..on_top
    };
    assert_eq!(state(found(&mesh, on_side(0)).as_ref()), AnchorState::Lost);
    let side = found(&mesh, on_side(7)).expect("number 7 is within reach");
    assert_eq!(side.spot.origin, 7);
    assert!((side.off_mm - 0.2).abs() < 1e-4, "{}", side.off_mm);
}

#[test]
fn a_place_says_how_far_it_moved() {
    let spot = Spot {
        at: DVec3::new(5.0, 5.0, 10.0),
        facing: DVec3::Z,
        origin: 0,
    };
    let at = |top_mm| state(found(&cube(top_mm), spot).as_ref());
    assert_eq!(at(10.03), AnchorState::Held);
    let AnchorState::Moved { by_mm } = at(10.3) else {
        panic!("0.3 mm is within reach: {:?}", at(10.3));
    };
    assert!((by_mm - 0.3).abs() < 1e-4, "{by_mm}");
    assert_eq!(at(10.8), AnchorState::Lost);
}
