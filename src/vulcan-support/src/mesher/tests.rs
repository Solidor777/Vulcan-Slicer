// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for standing supports and shaping them into a mesh.

use std::collections::HashMap;
use std::sync::Arc;

use glam::DVec3;
use glam::{DAffine3, Vec3};
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Mesh, Spot};
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext, TaskEnd};

use super::*;
use crate::column::{Column, SupportPoint, columns};
use crate::fixtures::block;
use crate::groups::{Group, Shape, SupportType};
use crate::placed::{Clearances, ModelParts};
use crate::set::{Base, Braces, HandBrace, Maker, Tip};

/// Runs `work` on a worker.
fn on_worker<T: Send + 'static>(work: impl FnOnce(&TaskContext) -> T + Send + 'static) -> T {
    let pool = Pool::new(PoolConfig {
        workers: 3,
        screen_workers: 1,
    });
    match pool.submit(Queue::Background, "test", work).wait() {
        TaskEnd::Done(done) => done,
        _ => panic!("the work did not finish"),
    }
}

/// The medium type.
fn medium() -> SupportType {
    SupportType {
        name: "Medium".to_owned(),
        tip_mm: 0.35,
        tip_depth_mm: 0.07,
        head_mm: 2.0,
        trunk_mm: 1.0,
        foot_mm: 6.0,
        foot_height_mm: 0.8,
        widest_trunk_mm: 3.0,
        most_tips: 6,
        distance_mm: 0.6,
        steepest_lean_deg: 45.0,
        small_pillars: true,
    }
}

/// An empty set of supports of the medium type in `shape`.
fn empty_set(shape: Shape, raft: Raft, braces: Braces) -> SupportSet {
    SupportSet {
        base: Base {
            lift_mm: 5.0,
            raft,
            braces,
            on_model: true,
        },
        passes: 1,
        types: Vec::new(),
        groups: vec![Group {
            size: medium(),
            shape,
            lean_deg: 45.0,
            spacing_mm: 4.0,
        }],
        tips: Vec::new(),
        trees: Vec::new(),
        braces: Vec::new(),
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
    }
}

/// One support for `column`, which must stand: its tip, the joint under the head and the trunk.
fn tree_of(column: &Column, radius_mm: f32) -> SupportTree {
    let tip = TreeNode {
        position: column.contact,
        radius_mm,
        parent: (column.neck != column.contact).then_some(1),
        point: Some(column.point),
        head: None,
    };
    let mut nodes = vec![tip];
    if tip.parent.is_some() {
        nodes.push(TreeNode {
            position: column.neck,
            parent: None,
            point: None,
            ..tip
        });
    }
    let root = nodes.len() - 1;
    SupportTree::new(nodes, root, column.landing.expect("the support stands"))
}

/// Stands a support of `set`'s group at each of `contacts` under `model`, and meshes the set.
fn supported(
    model: Vec<Mesh>,
    contacts: Vec<Vec3>,
    mut set: SupportSet,
    task: &TaskContext,
) -> (Vec<Column>, SupportSet, Mesh) {
    let parts = model
        .into_iter()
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
    let placed = Placed::new(&model, &clearances);
    let profile = SupportProfile::of(&set.groups[0], &set.base);
    let points: Vec<SupportPoint> = contacts
        .into_iter()
        .map(|contact| SupportPoint { contact, group: 0 })
        .collect();
    let stood = columns(
        &points,
        &placed,
        Profiles::new(std::slice::from_ref(&profile)).expect("one profile"),
        task,
    )
    .expect("not cancelled");
    set.trees = stood
        .iter()
        .filter(|column| column.landing.is_ok())
        .map(|column| tree_of(column, profile.pillar_radius_mm()))
        .collect();
    let mesh = mesh(&mut set, &placed, task).expect("not cancelled");
    (stood, set, mesh)
}

/// A plate 1 mm thick with its underside at 20 mm, and a ledge 4 mm wide between 8 and 9 mm
/// whose near side is at `ledge_x`.
fn plate_over_a_ledge(ledge_x: f32) -> Vec<Mesh> {
    vec![
        block([-5.0, -5.0, 20.0], [5.0, 5.0, 21.0]),
        block([ledge_x, -5.0, 8.0], [ledge_x + 4.0, 5.0, 9.0]),
    ]
}

/// How far `point` is from the box from `low` to `high`.
fn from_block(point: Vec3, low: Vec3, high: Vec3) -> f32 {
    (low - point).max(point - high).max(Vec3::ZERO).length()
}

#[test]
fn a_vertical_support_reaches_from_the_plate_into_the_model() {
    let (_, _, mesh) = on_worker(|task| {
        supported(
            vec![block([-10.0, -10.0, 20.0], [10.0, 10.0, 21.0])],
            vec![Vec3::new(0.0, 0.0, 20.0)],
            empty_set(Shape::Vertical, Raft::None, Braces::None),
            task,
        )
    });
    let bounds = mesh.bounds().expect("a support");
    assert!(bounds.min.z.abs() < 1e-5, "{bounds:?}");
    assert!((bounds.max.z - 20.07).abs() < 1e-4, "{bounds:?}");
    assert!(
        (bounds.max.x - bounds.min.x - 6.0).abs() < 1e-4,
        "{bounds:?}"
    );
    assert!(
        (bounds.max.y - bounds.min.y - 6.0).abs() < 1e-4,
        "{bounds:?}"
    );
}

#[test]
fn an_angled_support_goes_round_a_ledge() {
    let stand = |shape| {
        on_worker(move |task| {
            let (columns, _, _) = supported(
                plate_over_a_ledge(-2.0),
                vec![Vec3::new(0.0, 0.0, 20.0)],
                empty_set(shape, Raft::None, Braces::None),
                task,
            );
            columns[0]
        })
    };
    let angled = stand(Shape::Angled);
    let landing = angled.landing.expect("it stands");
    assert!(!landing.on_model, "{landing:?}");
    // The trunk runs from the neck to the top of the foot.
    let across = (landing.base - angled.neck).truncate().length();
    let lean = (across / (angled.neck.z - 0.8)).atan().to_degrees();
    assert!(lean > 0.0 && lean <= 45.01, "{lean}");

    let vertical = stand(Shape::Vertical).landing.expect("it stands");
    assert!(vertical.on_model, "{vertical:?}");
    assert!((vertical.base.z - 9.0).abs() < 1e-4, "{vertical:?}");
}

#[test]
fn trunks_keep_their_distance_from_an_overhang_over_a_ledge() {
    // Straight down, the trunk would pass 0.2 mm from the side of the ledge.
    let (columns, _, mesh) = on_worker(|task| {
        supported(
            plate_over_a_ledge(0.7),
            vec![Vec3::new(0.0, 0.0, 20.0)],
            empty_set(Shape::Angled, Raft::None, Braces::None),
            task,
        )
    });
    let neck = columns[0].neck;
    // Points along every edge: a tube's side has corners only at its ends.
    let beside: Vec<Vec3> = mesh
        .faces
        .iter()
        .flat_map(|face| {
            let [a, b, c] = face.map(|corner| mesh.vertices[corner as usize]);
            [(a, b), (b, c), (c, a)]
        })
        .flat_map(|(from, to)| (0..=200).map(move |step| from.lerp(to, step as f32 / 200.0)))
        .filter(|at| at.z > 0.8 && at.z <= neck.z)
        .collect();
    assert!(!beside.is_empty());
    for at in beside {
        let ledge = from_block(at, Vec3::new(0.7, -5.0, 8.0), Vec3::new(4.7, 5.0, 9.0));
        let plate = from_block(at, Vec3::new(-5.0, -5.0, 20.0), Vec3::new(5.0, 5.0, 21.0));
        assert!(ledge.min(plate) >= 0.55, "{at} is {ledge} and {plate} away");
    }
}

/// Fails unless each shell of `mesh` is closed, every edge used once each way, and faces
/// outward. Returns how many shells there are.
fn assert_closed_shells(mesh: &Mesh) -> usize {
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    let mut shell_of: Vec<usize> = (0..mesh.vertices.len()).collect();
    fn top(shell_of: &mut [usize], mut at: usize) -> usize {
        while shell_of[at] != at {
            shell_of[at] = shell_of[shell_of[at]];
            at = shell_of[at];
        }
        at
    }
    for face in &mesh.faces {
        for side in 0..3 {
            let (a, b) = (face[side], face[(side + 1) % 3]);
            *edges.entry((a, b)).or_default() += 1;
            let (a, b) = (
                top(&mut shell_of, a as usize),
                top(&mut shell_of, b as usize),
            );
            shell_of[a] = b;
        }
    }
    for (&(a, b), &uses) in &edges {
        assert_eq!(uses, 1, "edge {a} {b}");
        assert_eq!(
            edges.get(&(b, a)),
            Some(&1),
            "edge {a} {b} has no other side"
        );
    }
    let mut volumes: HashMap<usize, f64> = HashMap::new();
    for face in &mesh.faces {
        let [a, b, c] = face.map(|corner| mesh.vertices[corner as usize].as_dvec3());
        let shell = top(&mut shell_of, face[0] as usize);
        *volumes.entry(shell).or_default() += a.dot(b.cross(c)) / 6.0;
    }
    assert!(!volumes.is_empty());
    for volume in volumes.values() {
        assert!(*volume > 0.0, "a shell of volume {volume}");
    }
    volumes.len()
}

#[test]
fn every_shell_is_closed() {
    let rafts = [
        Raft::Plate { thickness_mm: 1.0 },
        // Thicker than its strips are wide.
        Raft::Strips { thickness_mm: 5.0 },
        Raft::None,
    ];
    let braces = [
        Braces::Zigzag { from_mm: 2.0 },
        Braces::Cross { from_mm: 2.0 },
    ];
    for raft in rafts {
        for braces in braces {
            let (set, mesh) = on_worker(move |task| {
                let mut set = empty_set(Shape::Vertical, raft, braces);
                set.braces.push(HandBrace {
                    first: 0,
                    second: 2,
                });
                set.tips = (0..3).map(tip).collect();
                let (_, set, mesh) = supported(
                    vec![block([-20.0, -10.0, 30.0], [20.0, 10.0, 31.0])],
                    // Feet as near to each other as the last two leave a strip shorter than its lean.
                    [-8.0, 0.0, 3.0].map(|x| Vec3::new(x, 1.0, 30.0)).to_vec(),
                    set,
                    task,
                );
                (set, mesh)
            });
            assert_eq!(set.tree_ends.len(), 3);
            assert_closed_shells(&mesh);
            if let Raft::Plate { thickness_mm } | Raft::Strips { thickness_mm } = raft {
                let reach = |z: f32| {
                    mesh.vertices
                        .iter()
                        .filter(|vertex| vertex.z == z)
                        .map(|vertex| vertex.x)
                        .fold(f32::MIN, f32::max)
                };
                assert!(
                    reach(0.0) < reach(thickness_mm),
                    "the raft at the plate is as wide as at its top"
                );
                let underside = mesh
                    .faces
                    .iter()
                    .map(|face| face.map(|corner| mesh.vertices[corner as usize]));
                for [a, b, c] in underside.filter(|face| face.iter().all(|at| at.z == 0.0)) {
                    let up = (b - a).cross(c - a).z;
                    assert!(up < 1e-4, "a face under the raft looks up: {a} {b} {c}");
                }
            }
        }
    }
}

#[test]
fn braces_tie_neighbours_and_the_pair_chosen_by_hand() {
    let shells = |braces: Braces, by_hand: bool| {
        let mesh = on_worker(move |task| {
            let mut set = empty_set(Shape::Vertical, Raft::None, braces);
            if by_hand {
                set.braces.push(HandBrace {
                    first: 0,
                    second: 2,
                });
            }
            set.tips = (0..3).map(tip).collect();
            let (_, _, mesh) = supported(
                vec![block([-20.0, -10.0, 30.0], [20.0, 10.0, 31.0])],
                [-8.0, 0.0, 8.0].map(|x| Vec3::new(x, 1.0, 30.0)).to_vec(),
                set,
                task,
            );
            mesh
        });
        assert_closed_shells(&mesh)
    };
    let plain = shells(Braces::None, false);
    let zigzag = shells(Braces::Zigzag { from_mm: 2.0 }, false) - plain;
    let cross = shells(Braces::Cross { from_mm: 2.0 }, false) - plain;
    // Both pairs of neighbours are tied, one strut to a level, and two where they cross.
    assert!(zigzag >= 2 && zigzag % 2 == 0, "{zigzag}");
    assert_eq!(cross, 2 * zigzag);
    assert!(shells(Braces::None, true) > plain);
}

/// A tip of the rule with number `number`.
fn tip(number: u32) -> Tip {
    Tip {
        spot: Spot {
            at: DVec3::new(f64::from(number), 0.0, 30.0),
            facing: -DVec3::Z,
            origin: 0,
        },
        maker: Maker::Rule {
            pass: 0,
            rule: number,
        },
    }
}
