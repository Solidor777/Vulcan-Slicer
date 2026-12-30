// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for changing fins by hand.

use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_geom::Spot;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext, TaskEnd};

use super::*;
use crate::fixtures::block;
use crate::groups::Shape;
use crate::placed::Clearances;
use crate::set::{Base, Braces, Raft};

fn group() -> Group {
    Group {
        size: SupportType {
            name: "Medium".to_owned(),
            tip_mm: 0.35,
            tip_depth_mm: 0.07,
            head_mm: 2.0,
            trunk_mm: 1.0,
            foot_mm: 6.0,
            foot_height_mm: 0.8,
            widest_trunk_mm: 3.0,
            most_tips: 8,
            distance_mm: 0.6,
            steepest_lean_deg: 45.0,
            small_pillars: true,
            tines: true,
            gap_mm: 0.6,
            tine_distance_mm: 4.0,
        },
        shape: Shape::Fin,
        lean_deg: 45.0,
        spacing_mm: 4.0,
    }
}

/// A place on the underside of the ledge.
fn spot(x: f64, y: f64) -> Spot {
    Spot {
        at: DVec3::new(x, y, 10.0),
        facing: DVec3::NEG_Z,
        origin: 0,
    }
}

/// Runs `work` on a worker, over a ledge with its underside at 10 mm from x = -20 to 20, another
/// as high from x = 30 on, and what is in `beside`, with an empty set.
fn under_a_ledge(
    beside: Vec<vulcan_geom::Mesh>,
    work: impl FnOnce(&ModelParts, &Placed<'_>, SupportSet) + Send + 'static,
) {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let end = pool
        .submit(Queue::Background, "test", move |task: &TaskContext| {
            let ledges = [
                block([-20.0, -20.0, 10.0], [20.0, 20.0, 12.0]),
                block([30.0, -20.0, 10.0], [40.0, 20.0, 12.0]),
            ];
            let parts = ledges
                .into_iter()
                .chain(beside)
                .map(|mesh| {
                    let tree = SurfaceTree::new(&mesh, task).expect("not cancelled");
                    (Arc::new(mesh), Arc::new(tree), DAffine3::IDENTITY, true)
                })
                .collect();
            let model = ModelParts {
                parts,
                frame: DAffine3::IDENTITY,
            };
            let clearances = Clearances::default();
            let set = SupportSet {
                base: Base {
                    lift_mm: 5.0,
                    raft: Raft::None,
                    braces: Braces::None,
                    on_model: true,
                },
                passes: 1,
                types: Vec::new(),
                groups: Vec::new(),
                tips: Vec::new(),
                trees: Vec::new(),
                braces: Vec::new(),
                fins: Vec::new(),
                rules: Vec::new(),
                edits: Vec::new(),
                tree_ends: Vec::new(),
                fin_ends: Vec::new(),
            };
            work(&model, &Placed::new(&model, &clearances), set);
        })
        .wait();
    assert!(matches!(end, TaskEnd::Done(())), "the work did not finish");
}

/// The hand edit the fins are drawn by.
const HAND: Maker = Maker::Hand { pass: 0, edit: 1 };

/// Where the walls of the one fin of `set` begin and end.
fn walls(set: &SupportSet) -> Vec<[[f32; 2]; 2]> {
    let [fin] = &set.fins[..] else {
        panic!("one fin, not {}", set.fins.len());
    };
    fin.pieces
        .iter()
        .map(|piece| {
            let (first, last) = (piece.stations[0], piece.stations[piece.stations.len() - 1]);
            [first, last].map(|station| station.top.truncate().to_array())
        })
        .collect()
}

#[test]
fn a_fin_is_moved_stretched_and_removed() {
    under_a_ledge(Vec::new(), |model, placed, mut set| {
        let ends = [spot(-15.0, 0.0), spot(5.0, 0.0)];
        add_fin(&mut set, ends, group(), HAND, model, placed).expect("room");
        assert_eq!(walls(&set), [[[-15.0, 0.0], [5.0, 0.0]]]);

        let to = [spot(-15.0, 5.0), spot(5.0, 5.0)];
        move_fin(&mut set, 0, to, model, placed).expect("room");
        assert_eq!(walls(&set), [[[-15.0, 5.0], [5.0, 5.0]]]);

        let to = [spot(-15.0, 5.0), spot(15.0, 5.0)];
        move_fin(&mut set, 0, to, model, placed).expect("room");
        assert_eq!(walls(&set), [[[-15.0, 5.0], [15.0, 5.0]]]);

        remove_fins(&mut set, &[0]);
        assert!(set.fins.is_empty() && set.groups.is_empty());
    });
}

#[test]
fn an_edit_follows_the_nearest_fin_of_its_rule() {
    under_a_ledge(Vec::new(), |model, placed, mut set| {
        for y in [-8.0, 0.0] {
            let ends = [spot(-10.0, y), spot(10.0, y)];
            let maker = Maker::Rule { pass: 0, rule: 1 };
            add_fin(&mut set, ends, group(), maker, model, placed).expect("room");
        }
        let follow = |y| {
            let named = [spot(10.0, y), spot(-10.0, y)];
            follow_fin(&set, named, &[], &DAffine3::IDENTITY).map(|(fin, _)| fin)
        };
        assert_eq!(follow(1.5), Some(1));
        assert_eq!(follow(2.5), None);
    });
}

#[test]
fn a_fin_over_a_post_opens_there() {
    // A post 4 mm wide, up to half the height of the ledge.
    let post = block([-2.0, -2.0, 0.0], [2.0, 2.0, 5.0]);
    under_a_ledge(vec![post], |model, placed, mut set| {
        let ends = [spot(-12.0, 0.0), spot(12.0, 0.0)];
        add_fin(&mut set, ends, group(), HAND, model, placed).expect("room");
        assert_eq!(walls(&set).len(), 2);
        let missing = set.fins[0].missing_mm;
        assert!((missing - 8.0).abs() <= 1.001, "{missing}");
    });
}

#[test]
fn a_drawn_line_ends_where_the_surface_does() {
    under_a_ledge(Vec::new(), |model, placed, mut set| {
        // The ledge ends at x = 20; the second place is on the one beyond the gap.
        let ends = [spot(5.0, 0.0), spot(35.0, 0.0)];
        add_fin(&mut set, ends, group(), HAND, model, placed).expect("room");
        assert!(walls(&set).iter().all(|[_, last]| last[0] <= 20.0));
        let missing = set.fins[0].missing_mm;
        assert!((missing - 15.0).abs() <= 0.501, "{missing}");
    });
}
