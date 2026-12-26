// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for painted areas.

use std::sync::Arc;

use glam::{DVec3, Vec3};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::Mesh;
use crate::surface::SurfaceTree;

/// A box from the origin to `size`, two triangles to a side; the sides are -Z, +Z, -Y, +Y, -X, +X.
fn cuboid(size: Vec3) -> Mesh {
    let vertices = (0..8)
        .map(|i: u32| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) * size)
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
    Mesh::new(vertices, faces)
}

/// The mesh with each triangle cut into four at the middles of its sides.
fn split(mesh: &Mesh) -> Mesh {
    let mut vertices = mesh.vertices.clone();
    let mut middles = std::collections::HashMap::new();
    let mut faces = Vec::new();
    for &[a, b, c] in &mesh.faces {
        let mut middle = |from: u32, to: u32| {
            *middles
                .entry((from.min(to), from.max(to)))
                .or_insert_with(|| {
                    vertices
                        .push((mesh.vertices[from as usize] + mesh.vertices[to as usize]) / 2.0);
                    vertices.len() as u32 - 1
                })
        };
        let (ab, bc, ca) = (middle(a, b), middle(b, c), middle(c, a));
        faces.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
    }
    Mesh::new(vertices, faces)
}

fn painted(mesh: &Mesh, marks: Vec<PaintMark>) -> Painted {
    let mesh = Arc::new(mesh.clone());
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "test", move |task| {
        let tree = SurfaceTree::new(&mesh, task)?;
        let body = Surface {
            mesh: &mesh,
            tree: &tree,
        };
        let marks: Vec<_> = (1..).zip(marks).collect();
        find_paint(&marks, &body, DVec3::ONE, task)
    });
    match task.wait() {
        TaskEnd::Done(Ok((painted, _))) => painted,
        _ => panic!("the paint was not found"),
    }
}

fn spot(at: DVec3, facing: DVec3) -> Spot {
    Spot {
        at,
        facing,
        origin: 0,
    }
}

/// A brush drawn along the front, -Y, side from `from` to `to` in x and z.
fn front_stroke(from: (f64, f64), to: (f64, f64), radius_mm: f64, erase: bool) -> PaintMark {
    let spots = [from, to].map(|(x, z)| spot(DVec3::new(x, 0.0, z), DVec3::NEG_Y));
    PaintMark::Stroke {
        spots: spots.to_vec(),
        radius_mm,
        erase,
    }
}

#[test]
fn a_painted_wall_is_not_painted_at_the_back() {
    let area = painted(
        &cuboid(Vec3::new(20.0, 1.0, 10.0)),
        vec![front_stroke((8.0, 5.0), (12.0, 5.0), 2.5, false)],
    );
    // Between the two spots, on both sides of the wall.
    let front = Vec3::new(10.0, 0.0, 5.0);
    let back = Vec3::new(10.0, 1.0, 5.0);
    assert!(area.covers(4, front, Vec3::NEG_Y));
    assert!(!area.covers(6, back, Vec3::Y));
}

#[test]
fn an_eraser_takes_away_only_what_lies_under_it() {
    let area = painted(
        &cuboid(Vec3::new(20.0, 1.0, 10.0)),
        vec![
            front_stroke((5.0, 5.0), (15.0, 5.0), 2.5, false),
            front_stroke((10.0, 5.0), (10.0, 5.0), 1.0, true),
        ],
    );
    let covered = |x| area.covers(4, Vec3::new(x, 0.0, 5.0), Vec3::NEG_Y);
    assert!(!covered(10.0));
    assert!(covered(8.5));
    assert!(covered(11.5));
}

#[test]
fn paint_stays_after_the_surface_is_cut_into_other_triangles() {
    let marks = vec![
        front_stroke((2.0, 2.0), (8.0, 7.0), 2.5, false),
        PaintMark::Fill {
            spot: spot(DVec3::new(3.0, 4.0, 10.0), DVec3::Z),
            angle_deg: 30.0,
            erase: false,
        },
    ];
    let whole = cuboid(Vec3::splat(10.0));
    let cut = split(&whole);
    let (before, after) = (painted(&whole, marks.clone()), painted(&cut, marks));
    let mut covered = 0;
    for point in 0..1000 {
        // A point of one of the twelve faces, and the one of its four parts it lies in.
        let share = |step: f32| (point as f32 * step).fract();
        let face = point % 12;
        let (mut u, mut v) = (share(0.754_877_7), share(0.569_840_3));
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        let [a, b, c] = whole.corners(face);
        let at = a + (b - a) * u + (c - a) * v;
        let facing = (b - a).cross(c - a).normalize();
        let part = match (u > 0.5, v > 0.5, u + v < 0.5) {
            (true, _, _) => 1,
            (_, true, _) => 2,
            (_, _, true) => 0,
            _ => 3,
        };
        let is_covered = before.covers(face as u32, at, facing);
        assert_eq!(
            after.covers((face * 4 + part) as u32, at, facing),
            is_covered,
            "{at}"
        );
        covered += u32::from(is_covered);
    }
    assert!((100..900).contains(&covered), "{covered}");
}

#[test]
fn a_fill_stops_at_an_edge_steeper_than_its_angle() {
    let area = painted(
        &cuboid(Vec3::splat(10.0)),
        vec![PaintMark::Fill {
            spot: spot(DVec3::new(3.0, 4.0, 10.0), DVec3::Z),
            angle_deg: 30.0,
            erase: false,
        }],
    );
    let top = [FoundMark::Faces {
        faces: FaceSet::of([2, 3].into_iter()),
        erase: false,
    }];
    assert_eq!(area.marks, top);
}
