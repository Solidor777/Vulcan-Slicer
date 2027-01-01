// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the outlines.

use glam::{DAffine3, DVec3};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

fn plan(solids: Vec<SolidToCut>, heights: &[f32], workers: usize) -> CutPlan {
    let pool = Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    });
    let heights = heights.to_vec();
    let task = pool.submit(Queue::Background, "plan", move |context| {
        CutPlan::new(solids, &heights, context)
    });
    let TaskEnd::Done(Ok(plan)) = task.wait() else {
        panic!("the cuts were neither cancelled nor broken");
    };
    plan
}

/// Adds the twelve triangles of a box from `min` to `max` to `mesh`, wound outwards.
fn add_box(mesh: &mut Mesh, min: [f32; 3], max: [f32; 3]) {
    let base = mesh.vertices.len() as u32;
    for corner in 0..8 {
        let pick = |axis: usize| {
            if corner >> axis & 1 == 0 {
                min[axis]
            } else {
                max[axis]
            }
        };
        mesh.vertices.push(Vec3::new(pick(0), pick(1), pick(2)));
    }
    let faces: [[u32; 3]; 12] = [
        [0, 1, 5],
        [0, 5, 4],
        [1, 3, 7],
        [1, 7, 5],
        [3, 2, 6],
        [3, 6, 7],
        [2, 0, 4],
        [2, 4, 6],
        [4, 5, 7],
        [4, 7, 6],
        [0, 2, 3],
        [0, 3, 1],
    ];
    mesh.faces
        .extend(faces.map(|face| face.map(|corner| base + corner)));
}

fn boxed(min: [f32; 3], max: [f32; 3]) -> Mesh {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, min, max);
    mesh
}

const HERE: PlateSpot = PlateSpot {
    turn: 0.0,
    shift: DVec2::ZERO,
};

fn solid(mesh: Mesh, shape: DAffine3, place: PlateSpot) -> SolidToCut {
    SolidToCut {
        mesh: Arc::new(mesh),
        shape,
        places: vec![place],
        skin: None,
    }
}

fn rings(outlines: &Outlines) -> Vec<&[Vec2]> {
    let mut from = 0;
    outlines
        .ring_ends
        .iter()
        .map(|&end| {
            let ring = &outlines.points[from..end as usize];
            from = end as usize;
            ring
        })
        .collect()
}

fn area(ring: &[Vec2]) -> f32 {
    (0..ring.len())
        .map(|at| ring[at].perp_dot(ring[(at + 1) % ring.len()]) / 2.0)
        .sum()
}

/// How often the rings wind counter-clockwise round `point`.
fn winding(outlines: &Outlines, point: Vec2) -> i32 {
    let mut winding = 0;
    for ring in rings(outlines) {
        for at in 0..ring.len() {
            let (a, b) = (ring[at], ring[(at + 1) % ring.len()]);
            let left = (b - a).perp_dot(point - a) > 0.0;
            if a.y <= point.y && b.y > point.y && left {
                winding += 1;
            } else if b.y <= point.y && a.y > point.y && !left {
                winding -= 1;
            }
        }
    }
    winding
}

#[test]
fn a_box_gives_one_ring_of_its_size_at_every_height() {
    let mesh = boxed([0.0, 0.0, 0.0], [10.0, 20.0, 5.0]);
    let heights = [0.025, 2.5, 5.0];
    let plan = plan(vec![solid(mesh, DAffine3::IDENTITY, HERE)], &heights, 2);
    for cut in 0..heights.len() {
        let outlines = plan.outlines(cut);
        let rings = rings(&outlines);
        assert_eq!(rings.len(), 1, "cut {cut}");
        assert_eq!(area(rings[0]), 200.0, "cut {cut}");
        let min = outlines.points.iter().copied().reduce(Vec2::min);
        let max = outlines.points.iter().copied().reduce(Vec2::max);
        assert_eq!((min, max), (Some(Vec2::ZERO), Some(Vec2::new(10.0, 20.0))));
        assert!(outlines.closed_gaps.is_empty());
    }
}

#[test]
fn overlapping_boxes_and_a_cavity_keep_their_winding() {
    let mut mesh = boxed([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    add_box(&mut mesh, [5.0, 0.0, 0.0], [15.0, 10.0, 10.0]);
    let cavity = mesh.faces.len();
    add_box(&mut mesh, [1.0, 1.0, 1.0], [3.0, 3.0, 3.0]);
    for face in &mut mesh.faces[cavity..] {
        face.swap(1, 2);
    }
    let outlines = plan(vec![solid(mesh, DAffine3::IDENTITY, HERE)], &[2.0], 2).outlines(0);
    assert_eq!(outlines.ring_ends.len(), 3);
    assert_eq!(winding(&outlines, Vec2::new(7.0, 5.0)), 2);
    assert_eq!(winding(&outlines, Vec2::new(12.0, 5.0)), 1);
    assert_eq!(winding(&outlines, Vec2::new(2.0, 2.0)), 0);
}

#[test]
fn a_small_gap_is_closed_and_reported() {
    let mut mesh = boxed([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    // The lower triangle of the front face, which the cut crosses for 1 mm.
    mesh.faces.remove(0);
    let outlines = plan(vec![solid(mesh, DAffine3::IDENTITY, HERE)], &[9.0], 2).outlines(0);
    let rings = rings(&outlines);
    assert_eq!(rings.len(), 1);
    assert!((area(rings[0]) - 100.0).abs() < 1e-3);
    let [gap] = outlines.closed_gaps[..] else {
        panic!("one gap, not {:?}", outlines.closed_gaps);
    };
    assert!((gap.from.distance(gap.to) - 1.0).abs() < 1e-3);
    assert_eq!((gap.from.y, gap.to.y), (0.0, 0.0));
}

#[test]
fn a_copy_gives_the_rings_of_a_separate_model() {
    let mesh = boxed([1.0, 2.0, 0.0], [11.0, 6.0, 5.0]);
    let spot = PlateSpot {
        turn: 0.7,
        shift: DVec2::new(12.0, 5.0),
    };
    let moved =
        DAffine3::from_translation(DVec3::new(12.0, 5.0, 0.0)) * DAffine3::from_rotation_z(0.7);
    let copy = plan(
        vec![solid(mesh.clone(), DAffine3::IDENTITY, spot)],
        &[2.5],
        2,
    )
    .outlines(0);
    let separate = plan(vec![solid(mesh, moved, HERE)], &[2.5], 2).outlines(0);
    assert_eq!(copy.ring_ends, separate.ring_ends);
    for (a, b) in copy.points.iter().zip(&separate.points) {
        assert!(a.distance(*b) < 0.0005, "{a} and {b}");
    }
}

#[test]
fn outlines_name_their_solid_and_place() {
    let place = |x: f64| PlateSpot {
        turn: 0.0,
        shift: DVec2::new(x, 0.0),
    };
    let first = solid(
        boxed([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
        DAffine3::IDENTITY,
        HERE,
    );
    // The lower triangle of the front face is left out, so that each place has a gap.
    let mut open = boxed([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    open.faces.remove(0);
    let mut second = solid(open, DAffine3::IDENTITY, place(20.0));
    second.places.push(place(40.0));

    let outlines = plan(vec![first, second], &[9.0], 2).outlines(0);
    assert_eq!(outlines.ring_parts, [[0, 0], [1, 0], [1, 1]]);
    assert_eq!(outlines.closed_gaps.len(), 2);

    let only = outlines.only(|solid, place| (solid, place) == (1, 1));
    assert_eq!(rings(&only), [rings(&outlines)[2]]);
    assert_eq!(only.ring_parts, [[1, 1]]);
    assert!(only.points.iter().all(|point| point.x >= 40.0));
    assert!(only.closed_gaps.is_empty());
    assert!(only.areas_mm2.is_empty());
}

#[test]
fn the_outlines_are_the_same_on_1_and_7_workers() {
    // Enough boxes that every parallel loop has several pieces.
    let outlines = |workers| {
        let mut mesh = Mesh::default();
        for at in 0..1500 {
            let x = (at % 40) as f32 * 3.0;
            let y = (at / 40) as f32 * 3.0;
            add_box(&mut mesh, [x, y, 0.0], [x + 2.0, y + 2.0, 2.0]);
        }
        plan(vec![solid(mesh, DAffine3::IDENTITY, HERE)], &[1.0], workers).outlines(0)
    };
    let one = outlines(1);
    assert_eq!(one.ring_ends.len(), 1500);
    assert_eq!(one, outlines(7));
}
