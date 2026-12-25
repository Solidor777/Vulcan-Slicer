// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for growing trees.

use std::sync::Arc;

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext, TaskEnd};

use super::*;
use crate::fixtures::block;
use crate::groups::{Group, SupportType};
use crate::placed::{Clearances, ModelParts};
use crate::set::{Base, Braces, Raft};

/// Runs `work` on a pool of `workers`.
fn on_workers<T: Send + 'static>(
    workers: usize,
    work: impl FnOnce(&TaskContext) -> T + Send + 'static,
) -> T {
    let pool = Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    });
    match pool.submit(Queue::Background, "test", work).wait() {
        TaskEnd::Done(done) => done,
        _ => panic!("the work did not finish"),
    }
}

/// A plate 40 mm square with its underside 30 mm up, its faces outward.
fn plate() -> Mesh {
    block([-20.0, -20.0, 30.0], [20.0, 20.0, 32.0])
}

/// How many bands and slices the sphere is cut into.
const BANDS: u32 = 48;
const SLICES: u32 = 96;

/// The sphere of `radius` about `centre`, its faces outward.
fn sphere(centre: Vec3, radius: f32) -> Mesh {
    let mut corners = Vec::new();
    for band in 0..=BANDS {
        let (sin, cos) = (std::f32::consts::PI * band as f32 / BANDS as f32).sin_cos();
        for slice in 0..SLICES {
            let (y, x) = (std::f32::consts::TAU * slice as f32 / SLICES as f32).sin_cos();
            corners.push(centre + Vec3::new(sin * x, sin * y, -cos) * radius);
        }
    }
    let mut faces = Vec::new();
    for band in 0..BANDS {
        for slice in 0..SLICES {
            let at = |band: u32, slice: u32| band * SLICES + slice % SLICES;
            let [a, b] = [at(band, slice), at(band, slice + 1)];
            let [c, d] = [at(band + 1, slice + 1), at(band + 1, slice)];
            // The bands at the poles are triangles.
            if band > 0 {
                faces.push([a, c, b]);
            }
            if band + 1 < BANDS {
                faces.push([a, d, c]);
            }
        }
    }
    Mesh::new(corners, faces)
}

fn group(name: &str, tip_mm: f32, trunk_mm: f32) -> Group {
    Group {
        size: SupportType {
            name: name.to_owned(),
            tip_mm,
            tip_depth_mm: 0.07,
            head_mm: 2.0,
            trunk_mm,
            foot_mm: 6.0,
            foot_height_mm: 0.8,
            widest_trunk_mm: 3.0,
            most_tips: 6,
            distance_mm: 0.6,
            steepest_lean_deg: 45.0,
            small_pillars: true,
        },
        shape: Shape::Tree,
        lean_deg: 45.0,
        spacing_mm: 4.0,
    }
}

/// Grows `points` under `model` beside `beside`, group 0 being Heavy and group 1 Light.
fn grown(
    model: Mesh,
    points: &[SupportPoint],
    beside: &[SupportTree],
    task: &TaskContext,
) -> Grown {
    let base = Base {
        lift_mm: 5.0,
        raft: Raft::None,
        braces: Braces::None,
        on_model: true,
    };
    let sizes = [group("Heavy", 0.45, 1.2), group("Light", 0.25, 0.8)]
        .map(|group| SupportProfile::of(&group, &base));
    let tree = SurfaceTree::new(&model, task).expect("not cancelled");
    let model = ModelParts {
        parts: vec![(Arc::new(model), Arc::new(tree), DAffine3::IDENTITY, true)],
        frame: DAffine3::IDENTITY,
    };
    let clearances = Clearances::default();
    let placed = Placed::new(&model, &clearances);
    let profiles = Profiles::new(&sizes).expect("two groups");
    grow(points, beside, &placed, profiles, task).expect("not cancelled")
}

fn point(x: f32, y: f32, group: u16) -> SupportPoint {
    SupportPoint {
        contact: Vec3::new(x, y, 30.0),
        group,
    }
}

#[test]
fn near_tips_share_a_trunk() {
    let points = [(0.0, 0.0), (3.0, 0.0), (0.0, 3.0), (3.0, 3.0)].map(|(x, y)| point(x, y, 0));
    let made = on_workers(3, move |task| grown(plate(), &points, &[], task));

    assert_eq!(made.failed, []);
    let [tree] = &made.trees[..] else {
        panic!("one tree, not {}", made.trees.len());
    };
    assert_eq!(tree.tip_count(), 4);
    let nodes = tree.nodes();
    for (child, parent) in tree.struts() {
        let along = nodes[child].position - nodes[parent].position;
        assert!(along.truncate().length() <= along.z + 1e-3, "{along}");
    }
}

#[test]
fn a_thin_tree_runs_into_a_thicker_one_only_when_asked() {
    let (alone, beside) = on_workers(3, |task| {
        let heavy = grown(plate(), &[point(0.0, 0.0, 0)], &[], task).trees;
        let light = [point(4.0, 0.0, 1)];
        (
            grown(plate(), &light, &[], task),
            grown(plate(), &light, &heavy, task),
        )
    });

    let landing = |made: &Grown| {
        let [tree] = &made.trees[..] else {
            panic!("one tree, not {}", made.trees.len());
        };
        tree.landing()
    };
    assert!(landing(&beside).on_support);
    assert!(!landing(&alone).on_support && !landing(&alone).on_model);
}

#[test]
fn the_same_trees_with_one_worker_and_eight() {
    let (centre, radius) = (Vec3::new(0.0, 0.0, 40.0), 20.0);
    // Points spread over the lower cap by the additive recurrence of the plastic number.
    let points: Vec<SupportPoint> = (0..300)
        .map(|at| {
            let share = |step: f64| (at as f64 * step).fract() as f32;
            let turn = std::f32::consts::TAU * share(0.754_877_666_246_693);
            let down = 0.3 + 0.69 * share(0.569_840_290_998_053);
            let out = (1.0 - down * down).sqrt();
            let way = Vec3::new(out * turn.cos(), out * turn.sin(), -down);
            SupportPoint {
                contact: centre + way * radius,
                group: (at % 2) as u16,
            }
        })
        .collect();
    let [one, eight] = [1, 8].map(|workers| {
        let points = points.clone();
        on_workers(workers, move |task| {
            grown(sphere(centre, radius), &points, &[], task)
        })
    });

    assert!(
        one.trees.len() < 300 - one.failed.len(),
        "tips share trunks"
    );
    assert_eq!(one, eight);
}

/// A foot whose end hangs past the edge of what it stands on prints in the air until it reaches
/// the face, so it stands further in or somewhere else.
#[test]
fn no_foot_hangs_past_the_edge_of_a_ledge() {
    // The ledge ends 0.1 mm past the contact, less than half a tip; a long drop, then a short one.
    for ledge_mm in [15.0, 27.0] {
        let made = on_workers(3, move |task| {
            let mut model = plate();
            let ledge = block([-20.0, -20.0, ledge_mm - 5.0], [0.1, 20.0, ledge_mm]);
            let first = model.vertices.len() as u32;
            model.vertices.extend(ledge.vertices);
            let faces = ledge.faces.into_iter();
            model
                .faces
                .extend(faces.map(|face| face.map(|corner| corner + first)));
            grown(model, &[point(0.0, 0.0, 0)], &[], task)
        });

        assert_eq!(made.failed, [], "over a ledge at {ledge_mm} mm");
        let [tree] = &made.trees[..] else {
            panic!("one tree, not {}", made.trees.len());
        };
        let foot = tree.landing();
        assert!(
            !foot.on_model || foot.base.x < -0.1,
            "over a ledge at {ledge_mm} mm it stands at {}",
            foot.base
        );
    }
}
