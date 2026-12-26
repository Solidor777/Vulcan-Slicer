// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for skins.

use std::sync::Arc;

use glam::{DAffine3, DVec2, Vec2};
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext, TaskEnd};

use super::*;
use crate::outlines::{CutPlan, Outlines, PlateSpot, SkinToCut, SolidToCut};
use crate::paint::FoundMark;
use crate::repair::open_edges;

const DEPTH_MM: f32 = 0.2;

fn run<T: Send + 'static>(
    workers: usize,
    work: impl FnOnce(&TaskContext) -> T + Send + 'static,
) -> T {
    let pool = Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    });
    match pool.submit(Queue::Background, "skin", work).wait() {
        TaskEnd::Done(done) => done,
        _ => panic!("the work did not end"),
    }
}

fn perlin(faces: FaceSet) -> Skin {
    Skin {
        settings: SkinSettings {
            pattern: Pattern::Perlin,
            depth_mm: DEPTH_MM,
            point_mm: 0.3,
            feature_mm: 1.0,
            detail: 4,
            roughness: 0.5,
            wave_mm: 2.0,
            shift: 0.5,
            every_mm: 0.2,
            first_layer: false,
            seed: 1,
        },
        size: DVec3::ONE,
        middle: Vec3::ZERO,
        half_width_mm: 10.0,
        faces,
        paint: None,
        calm: Vec::new(),
    }
}

fn outlines(
    mesh: &Mesh,
    skin: Option<SkinToCut>,
    heights: &[f32],
    task: &TaskContext,
) -> Vec<Outlines> {
    let solid = SolidToCut {
        mesh: Arc::new(mesh.clone()),
        shape: DAffine3::IDENTITY,
        places: vec![PlateSpot {
            turn: 0.0,
            shift: DVec2::ZERO,
        }],
        skin,
    };
    let plan = CutPlan::new(vec![solid], heights, task).expect("not stopped");
    (0..heights.len()).map(|cut| plan.outlines(cut)).collect()
}

fn to_cut(skin: Skin, smooth_below_mm: f32) -> Option<SkinToCut> {
    Some(SkinToCut {
        skin: Arc::new(skin),
        smooth_below_mm,
    })
}

/// The upright faces of a body whose rings of corners are `bottom` and the same `height` higher,
/// counter-clockwise for an outer wall.
fn walls(mesh: &mut Mesh, bottom: &[Vec2], height: f32) {
    let base = mesh.vertices.len() as u32;
    let count = bottom.len() as u32;
    for z in [0.0, height] {
        mesh.vertices.extend(bottom.iter().map(|at| at.extend(z)));
    }
    for at in 0..count {
        let next = (at + 1) % count;
        let [a, b, c, d] = [at, next, next + count, at + count].map(|corner| base + corner);
        mesh.faces.extend([[a, b, c], [a, c, d]]);
    }
}

/// A closed prism over a convex ring, its walls first.
fn prism(ring: &[Vec2], height: f32) -> Mesh {
    let mut mesh = Mesh::default();
    walls(&mut mesh, ring, height);
    let count = ring.len() as u32;
    for at in 1..count - 1 {
        mesh.faces.push([0, at + 1, at]);
        mesh.faces.push([count, count + at, count + at + 1]);
    }
    mesh
}

fn square(half: f32) -> [Vec2; 4] {
    [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|at| Vec2::from(at) * half)
}

fn cylinder() -> Mesh {
    let ring: Vec<Vec2> = (0..128)
        .map(|at| Vec2::from_angle(at as f32 / 128.0 * TAU) * 10.0)
        .collect();
    prism(&ring, 2.0)
}

/// The furthest a point of the rings of `from` is from the rings of `to`, mm.
fn apart(from: &Outlines, to: &Outlines) -> f32 {
    let mut start = 0;
    let mut sides = Vec::new();
    for &end in &to.ring_ends {
        let ring = &to.points[start..end as usize];
        start = end as usize;
        sides.extend((0..ring.len()).map(|at| (ring[at], ring[(at + 1) % ring.len()])));
    }
    let off = |point: Vec2| {
        sides.iter().fold(f32::INFINITY, |nearest, &(a, b)| {
            let along = b - a;
            let share = ((point - a).dot(along) / along.length_squared()).clamp(0.0, 1.0);
            nearest.min(point.distance(a + along * share))
        })
    };
    from.points
        .iter()
        .fold(0.0, |most, &point| most.max(off(point)))
}

#[test]
fn a_layer_and_the_skinned_mesh_agree() {
    let heights = [0.51, 1.03, 1.57];
    let (layers, cuts) = run(3, move |task| {
        let mesh = cylinder();
        // The walls, two faces for each side.
        let skin = perlin(FaceSet::of(0..256));
        let (refined, _) =
            skinned(&mesh, &skin, DAffine3::IDENTITY, 0.0, usize::MAX, task).expect("not stopped");
        let layers = outlines(&mesh, to_cut(skin, 0.0), &heights, task);
        (layers, outlines(&refined, None, &heights, task))
    });
    for (layer, cut) in layers.iter().zip(&cuts) {
        let (there, back) = (apart(layer, cut), apart(cut, layer));
        assert!(there <= 0.05 && back <= 0.05, "{there} and {back}");
        // The skin is there to agree on.
        let radii = layer.points.iter().map(|point| point.length());
        assert!(radii.fold(0.0, f32::max) > 10.05);
    }
}

#[test]
fn a_skin_is_the_same_with_one_and_eight_workers() {
    let skinned_by = |workers| {
        run(workers, |task| {
            let mesh = cylinder();
            let skin = perlin(FaceSet::all(mesh.faces.len()));
            let (refined, _) =
                skinned(&mesh, &skin, DAffine3::IDENTITY, 0.0, 200_000, task).expect("not stopped");
            let layers = outlines(&mesh, to_cut(skin, 0.0), &[0.51, 1.57], task);
            (refined.hash(), layers)
        })
    };
    assert_eq!(skinned_by(1), skinned_by(8));
}

#[test]
fn corners_stay_and_the_first_layer_is_smooth() {
    let mesh = prism(&square(5.0), 10.0);
    let skin = perlin(FaceSet::all(mesh.faces.len()));
    let settings = skin.settings.clone();
    let (skinned, plain) = run(1, move |task| {
        let heights = [0.5, 5.0];
        let plain = outlines(&mesh, None, &heights, task);
        (outlines(&mesh, to_cut(skin, 1.0), &heights, task), plain)
    });
    assert_eq!(skinned[0], plain[0]);
    assert!(skinned[1].points.len() > plain[1].points.len());
    for corner in square(5.0) {
        let push = settings.push_mm(corner.extend(5.0), Vec3::ZERO, 10.0);
        let moved = corner + corner.normalize() * push;
        assert!(moved.distance(corner) <= DEPTH_MM * 2_f32.sqrt());
        let nearest = skinned[1]
            .points
            .iter()
            .map(|point| point.distance(moved))
            .fold(f32::INFINITY, f32::min);
        assert!(nearest < 1e-4, "{corner}: {nearest}");
    }
}

#[test]
fn a_skinned_mesh_is_closed() {
    let (faces, open) = run(3, |task| {
        let mesh = prism(&square(5.0), 10.0);
        let mut skin = perlin(FaceSet::all(mesh.faces.len()));
        skin.paint = Some(Painted {
            marks: vec![FoundMark::Balls {
                balls: vec![(Vec3::new(0.0, -5.0, 5.0), Vec3::NEG_Y)],
                radius_mm: 2.0,
                erase: false,
            }],
        });
        let (refined, _) =
            skinned(&mesh, &skin, DAffine3::IDENTITY, 0.0, 100_000, task).expect("not stopped");
        let open = open_edges(&refined, task).expect("not stopped");
        (refined.faces.len(), open)
    });
    assert!(faces > 12);
    assert!(open.is_empty(), "{} open edges", open.len());
}

#[test]
fn the_wall_of_a_hole_is_told_from_the_outside() {
    let holes = run(3, |task| {
        let (outer, mut inner) = (square(10.0), square(2.5));
        let mut mesh = Mesh::default();
        walls(&mut mesh, &outer, 5.0);
        // The wall of the hole runs the other way round, so that it looks into the hole.
        inner.reverse();
        walls(&mut mesh, &inner, 5.0);
        // The bottom and the top; the corner `i` of the hole, reversed, is number `3 - i`.
        for at in 0..4_u32 {
            let next = (at + 1) % 4;
            let (a, b, c, d) = (at, next, 8 + (3 - next), 8 + (3 - at));
            mesh.faces.extend([[a, c, b], [a, d, c]]);
            let [a, b, c, d] = [a + 4, b + 4, c + 4, d + 4];
            mesh.faces.extend([[a, b, c], [a, c, d]]);
        }
        assert!(open_edges(&mesh, task).expect("not stopped").is_empty());
        hole_faces(&mesh, DVec3::ONE, task).expect("not stopped")
    });
    for face in 0..8 {
        assert!(!holes.contains(face), "outer face {face}");
        assert!(holes.contains(face + 8), "face {face} of the hole");
    }
}

#[test]
fn every_pattern_keeps_to_its_depth_and_repeats() {
    let patterns = [
        Pattern::Classic,
        Pattern::Perlin,
        Pattern::Billow,
        Pattern::Ridged,
        Pattern::Cells,
        Pattern::Ripple,
    ];
    // Points scattered through a box 40 mm wide.
    let points: Vec<Vec3> = (0..10_000)
        .map(|i| {
            let share = |step: f32| (i as f32 * step).fract() - 0.5;
            Vec3::new(share(0.754_877_7), share(0.569_840_3), share(0.324_717_9)) * 40.0
        })
        .collect();
    for pattern in patterns {
        let pushed = |seed| -> Vec<f32> {
            let settings = SkinSettings {
                pattern,
                depth_mm: 0.2,
                point_mm: 0.3,
                feature_mm: 1.0,
                detail: 4,
                roughness: 0.5,
                wave_mm: 2.0,
                shift: 0.5,
                every_mm: 0.2,
                first_layer: false,
                seed,
            };
            let push = |&at| settings.push_mm(at, Vec3::ZERO, 10.0);
            points.iter().map(push).collect()
        };
        let first = pushed(1);
        let largest = first
            .iter()
            .fold(0.0_f32, |most, push| most.max(push.abs()));
        assert!(largest > 0.1 && largest <= 0.2, "{pattern:?}: {largest}");
        assert_eq!(pushed(1), first, "{pattern:?}");
        if pattern != Pattern::Ripple {
            assert_ne!(pushed(2), first, "{pattern:?}");
        }
    }
}

#[test]
fn a_painted_patch_is_refined_alone_and_without_gaps() {
    run(3, |task| {
        let mesh = prism(&square(20.0), 40.0);
        let mut skin = perlin(FaceSet::of(0..mesh.faces.len() as u32));
        skin.settings.detail = 1;
        let skinned = |skin: &Skin| {
            skinned(&mesh, skin, DAffine3::IDENTITY, 0.0, usize::MAX, task).expect("not stopped")
        };
        let (all, _) = skinned(&skin);
        let middle = Vec3::new(0.0, -20.0, 20.0);
        skin.paint = Some(crate::paint::Painted {
            marks: vec![FoundMark::Balls {
                balls: vec![(middle, Vec3::NEG_Y)],
                radius_mm: 3.0,
                erase: false,
            }],
        });
        let (patch, length) = skinned(&skin);
        assert_eq!(length, skin.settings.step_mm());
        assert!(patch.faces.len() * 20 < all.faces.len());
        assert!(open_edges(&patch, task).expect("not stopped").is_empty());
        // Every triangle that reaches into the paint is as fine as the skin asks.
        for face in 0..patch.faces.len() {
            let [a, b, c] = patch.corners(face);
            if ((a + b + c) / 3.0).distance(middle) < 3.0 {
                for (from, to) in [(a, b), (b, c), (c, a)] {
                    assert!(from.distance(to) <= length + 2.0 * DEPTH_MM, "{from} {to}");
                }
            }
        }
    });
}

#[test]
fn level_faces_are_split_where_the_paint_is_also_below_the_first_layer() {
    run(3, |task| {
        let mesh = prism(&square(20.0), 40.0);
        let mut skin = perlin(FaceSet::all(mesh.faces.len()));
        let middles = [(0.0, Vec3::NEG_Z), (40.0, Vec3::Z)].map(|(z, way)| (Vec3::Z * z, way));
        for (middle, way) in middles {
            skin.paint = Some(Painted {
                marks: vec![FoundMark::Balls {
                    balls: vec![(middle, way)],
                    radius_mm: 2.5,
                    erase: false,
                }],
            });
            let (refined, length) = skinned(&mesh, &skin, DAffine3::IDENTITY, 1.0, 2_000_000, task)
                .expect("not stopped");
            // A triangle whose middle is painted is small enough to show the brush's outline.
            let painted: Vec<[Vec3; 3]> = (0..refined.faces.len())
                .map(|face| refined.corners(face))
                .filter(|[a, b, c]| ((*a + *b + *c) / 3.0).distance(middle) < 2.5)
                .collect();
            assert!(!painted.is_empty(), "{middle}");
            for [a, b, c] in painted {
                for (from, to) in [(a, b), (b, c), (c, a)] {
                    assert!(from.distance(to) <= length, "{middle}: {from} {to}");
                }
            }
        }
    });
}

#[test]
fn the_rim_of_a_long_level_face_does_not_fold() {
    let turned = run(3, |task| {
        let ring = [[0.0, 0.0], [50.0, 0.0], [50.0, 3.0], [0.0, 3.0]].map(Vec2::from);
        let mesh = prism(&ring, 2.0);
        let mut skin = perlin(FaceSet::all(mesh.faces.len()));
        skin.settings.pattern = Pattern::Classic;
        let (refined, _) =
            skinned(&mesh, &skin, DAffine3::IDENTITY, 0.05, 2_000_000, task).expect("not stopped");
        // The area of the triangles of the top that look down.
        (0..refined.faces.len())
            .map(|face| refined.corners(face))
            .filter(|corners| corners.iter().all(|corner| corner.z == 2.0))
            .map(|[a, b, c]| (-(b - a).cross(c - a).z / 2.0).max(0.0))
            .sum::<f32>()
    });
    assert!(turned < 5.0, "{turned} mm2");
}
