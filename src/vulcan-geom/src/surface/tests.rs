// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the search tree over triangles.

use std::f64::consts::{PI, TAU};

use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

/// A cube of 10 mm with a corner at the origin.
fn cube() -> Mesh {
    let corners = (0..8)
        .map(|at| {
            let pick = |bit: u32| if at & bit != 0 { 10.0 } else { 0.0 };
            Vec3::new(pick(1), pick(2), pick(4))
        })
        .collect();
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .iter()
    .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
    .collect();
    Mesh::new(corners, faces)
}

/// A sphere of 20,000 faces and 5 mm radius round the origin.
fn sphere() -> Mesh {
    let (rings, around) = (100, 100);
    let at = |ring: u32, step: u32| {
        let down = PI * f64::from(ring) / f64::from(rings + 1);
        let turn = TAU * f64::from(step) / f64::from(around);
        let unit = DVec3::new(down.sin() * turn.cos(), down.sin() * turn.sin(), down.cos());
        (unit * 5.0).as_vec3()
    };
    let mut vertices = vec![at(0, 0), at(rings + 1, 0)];
    vertices.extend((1..=rings).flat_map(|ring| (0..around).map(move |step| at(ring, step))));
    // The corner of ring 1 to `rings` at a step round the axis.
    let corner = |ring: u32, step: u32| 2 + (ring - 1) * around + step % around;
    let mut faces = Vec::new();
    for step in 0..around {
        faces.push([0, corner(1, step), corner(1, step + 1)]);
        faces.push([1, corner(rings, step + 1), corner(rings, step)]);
        for ring in 1..rings {
            let (a, b) = (corner(ring, step), corner(ring, step + 1));
            let (c, d) = (corner(ring + 1, step), corner(ring + 1, step + 1));
            faces.extend([[a, c, d], [a, d, b]]);
        }
    }
    Mesh::new(vertices, faces)
}

/// Runs `look` with the tree of `mesh` on a worker.
fn searched<T: Send + 'static>(
    mesh: Mesh,
    look: impl FnOnce(&SurfaceTree, &Mesh) -> T + Send + 'static,
) -> T {
    let pool = Pool::new(PoolConfig::default());
    let task = pool.submit(Queue::Background, "test", move |task| {
        SurfaceTree::new(&mesh, task).map(|tree| look(&tree, &mesh))
    });
    match task.wait() {
        TaskEnd::Done(Ok(found)) => found,
        _ => panic!("the search did not finish"),
    }
}

#[test]
fn a_ray_finds_the_first_face() {
    let hit = searched(cube(), |tree, mesh| {
        tree.first_hit(mesh, DVec3::new(5.0, 5.0, 20.0), -DVec3::Z, 100.0)
    })
    .expect("the ray runs into the cube");
    assert_eq!(hit.at, DVec3::new(5.0, 5.0, 10.0));
    assert_eq!(hit.normal, DVec3::Z);
    assert_eq!(hit.distance_mm, 10.0);
}

/// A ball of 26 mm radius standing on z = 0, of 48 bands and 96 slices, with edges and corners
/// within a millionth of a millimetre of the plane x = 0.
fn ball() -> Mesh {
    let (bands, slices) = (48_u32, 96_u32);
    let mut vertices = Vec::new();
    for band in 0..=bands {
        let (sin, cos) = (std::f32::consts::PI * band as f32 / bands as f32).sin_cos();
        for slice in 0..slices {
            let turn = std::f32::consts::TAU * slice as f32 / slices as f32;
            let (y, x) = turn.sin_cos();
            vertices.push(Vec3::new(sin * x, sin * y, 1.0 - cos) * 26.0);
        }
    }
    let mut faces = Vec::new();
    for band in 0..bands {
        for slice in 0..slices {
            let at = |band: u32, slice: u32| {
                let pole = band == 0 || band == bands;
                band * slices + if pole { 0 } else { slice % slices }
            };
            let [a, b] = [at(band, slice), at(band, slice + 1)];
            let [c, d] = [at(band + 1, slice + 1), at(band + 1, slice)];
            if band > 0 {
                faces.push([a, b, c]);
            }
            if band + 1 < bands {
                faces.push([a, c, d]);
            }
        }
    }
    Mesh::new(vertices, faces)
}

#[test]
fn a_ray_beside_an_edge_meets_the_surface() {
    let missed = searched(ball(), |tree, mesh| {
        [-18.0, -14.0, -10.0, -6.0, -2.0]
            .into_iter()
            .filter(|&y| {
                let from = DVec3::new(0.0, y, -5.0);
                tree.first_hit(mesh, from, DVec3::Z, 100.0).is_none()
            })
            .collect::<Vec<_>>()
    });
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
fn the_nearest_face_that_looks_the_right_way() {
    let hit = searched(cube(), |tree, mesh| {
        tree.nearest(mesh, DVec3::new(9.8, 5.0, 10.0), 1.0, Some(DVec3::X), None)
    })
    .expect("the side face is in reach");
    assert_eq!(hit.normal, DVec3::X);
    assert!((hit.distance_mm - 0.2).abs() < 1e-5);
}

#[test]
fn the_nearest_point_agrees_with_a_look_at_every_face() {
    searched(sphere(), |tree, mesh| {
        assert_eq!(mesh.faces.len(), 20_000);
        // A linear congruential generator, with the multiplier of Knuth's MMIX.
        let mut seed = 1_u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 32) as f64 / f64::from(u32::MAX) * 14.0 - 7.0
        };
        for _ in 0..200 {
            let to = DVec3::new(next(), next(), next());
            let every = (0..mesh.faces.len() as u32)
                .map(|face| {
                    let point = parry(to.as_vec3());
                    let projection = triangle(mesh, face).project_local_point(point, true);
                    to.distance(double(projection.point))
                })
                .fold(f64::INFINITY, f64::min);
            let hit = tree
                .nearest(mesh, to, 100.0, None, None)
                .expect("the sphere is in reach");
            assert!((hit.distance_mm - every).abs() < 1e-5, "at {to}");
        }
    });
}
