// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for running rules.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Mesh, MeshHash};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::find::{Ask, Sheet, Solid, find};
use crate::groups::{Shape, SupportType};
use crate::mesher;
use crate::set::{Base, Braces, Raft};

mod shapes;
use shapes::{add_box, add_pin};

/// A table of 40 x 40 x 3 mm, its underside 10 mm up, on one leg.
fn table() -> Mesh {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [40.0, 40.0, 13.0], false);
    add_box(&mut mesh, [17.0, 17.0, 0.0], [23.0, 23.0, 10.5], false);
    mesh
}

fn size(name: &str, tip_mm: f32, trunk_mm: f32, foot_mm: f32) -> SupportType {
    SupportType {
        name: name.to_owned(),
        tip_mm,
        tip_depth_mm: 0.07,
        head_mm: 2.0,
        trunk_mm,
        foot_mm,
        foot_height_mm: 0.8,
        widest_trunk_mm: 3.0,
        most_tips: 6,
        distance_mm: 0.6,
        steepest_lean_deg: 45.0,
        small_pillars: true,
        tines: true,
        gap_mm: 0.6,
        tine_distance_mm: 4.0,
    }
}

fn heavy() -> SupportType {
    size("Heavy", 0.45, 1.2, 8.0)
}

fn medium() -> SupportType {
    size("Medium", 0.35, 1.0, 6.0)
}

fn light() -> SupportType {
    size("Light", 0.25, 0.8, 4.0)
}

fn rule(number: u32, place: Where, size: SupportType, shape: Shape, spacing_mm: f32) -> Rule {
    Rule {
        number,
        place,
        height_mm: [0.0, f32::INFINITY],
        area_mm2: [0.0, f32::INFINITY],
        group: Group {
            size,
            shape,
            lean_deg: 45.0,
            spacing_mm,
        },
        join: true,
    }
}

const OVERHANGS: Where = Where::Overhangs {
    from_deg: 45.0,
    to_deg: 90.0,
};

/// What `rules` give under `mesh` raised 5 mm, and the hash of its mesh, on `workers` workers.
fn supports(mesh: Mesh, rules: Vec<Rule>, workers: usize) -> (SupportSet, MeshHash) {
    supports_on(Raft::Plate { thickness_mm: 1.0 }, mesh, rules, workers)
}

/// [`supports`] with `raft` under them.
fn supports_on(raft: Raft, mesh: Mesh, rules: Vec<Rule>, workers: usize) -> (SupportSet, MeshHash) {
    let pool = Pool::new(PoolConfig {
        workers,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "rules", move |context| {
        let mesh = Arc::new(mesh);
        let tree = Arc::new(SurfaceTree::new(&mesh, context)?);
        let lift = DAffine3::from_translation(DVec3::new(0.0, 0.0, 5.0));
        let model = ModelParts {
            parts: vec![(mesh, tree, lift, true)],
            frame: lift,
        };
        let start = SupportSet {
            base: Base {
                lift_mm: 5.0,
                raft,
                braces: Braces::Zigzag { from_mm: 15.0 },
                on_model: true,
            },
            passes: 0,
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
        let surfaced = [Surfaced::default()];
        let mut set = run(&model, &surfaced, &rules, start, 0.05, context)?;
        let walls = fins::walls(&set, context)?;
        let clearances = Clearances::default();
        let placed = beside(&model, &clearances, walls.as_ref());
        let meshed = mesher::mesh(&mut set, &placed, context)?;
        Ok::<_, Cancelled>((set, meshed.hash()))
    });
    let TaskEnd::Done(Ok(made)) = task.wait() else {
        panic!("the rules were neither cancelled nor broken");
    };
    made
}

#[test]
fn a_second_rule_over_the_same_spots_adds_none() {
    let over = |number| rule(number, OVERHANGS, medium(), Shape::Tree, 4.0);
    let (set, _) = supports(table(), vec![over(1), over(2)], 2);
    assert!(set.rules[0].tips > 0);
    assert_eq!(set.rules[1].tips, 0);
    assert_eq!(set.tips.len(), set.rules[0].tips as usize);
}

#[test]
fn the_first_rule_gives_the_type() {
    for [first, second] in [[heavy(), light()], [light(), heavy()]] {
        let over = |number, size| rule(number, OVERHANGS, size, Shape::Tree, 4.0);
        let name = first.name.clone();
        let (set, _) = supports(table(), vec![over(1, first), over(2, second)], 2);
        assert!(!set.tips.is_empty());
        for tree in &set.trees {
            for (node, at) in tree.nodes().iter().enumerate() {
                if at.point.is_some() {
                    let group = &set.groups[usize::from(tree.head_group(node))];
                    assert_eq!(group.size.name, name);
                }
            }
        }
    }
}

#[test]
fn an_island_beside_a_support_still_gets_its_own() {
    let pins = [Vec3::new(5.0, 5.0, 8.0), Vec3::new(6.0, 5.0, 8.5)];
    let mut mesh = table();
    for point in pins {
        add_pin(&mut mesh, point, 0.4, 10.5 - point.z);
    }
    // Only the first pin is as low as the first rule looks.
    let lowest = Rule {
        height_mm: [0.0, 8.2],
        ..rule(1, Where::Lowest, heavy(), Shape::Vertical, 4.0)
    };
    let islands = rule(2, Where::Islands, medium(), Shape::Tree, 4.0);
    let (set, _) = supports(mesh, vec![lowest, islands], 2);
    for point in pins {
        let held = set
            .tips
            .iter()
            .any(|tip| tip.spot.at.distance(point.as_dvec3()) < 0.3);
        assert!(held, "no tip at {point}");
    }
}

#[test]
fn the_same_bytes_with_one_worker_and_eight() {
    let edges = Where::Edges {
        overhangs: true,
        islands: false,
        from_deg: 45.0,
        to_deg: 90.0,
    };
    let rules = || {
        let mut over_1_mm2 = rule(2, Where::Islands, medium(), Shape::Tree, 4.0);
        over_1_mm2.area_mm2 = [1.0, f32::INFINITY];
        vec![
            rule(1, Where::Lowest, heavy(), Shape::Vertical, 4.0),
            over_1_mm2,
            rule(3, OVERHANGS, medium(), Shape::Tree, 4.0),
            rule(4, edges, light(), Shape::Tree, 3.0),
            rule(5, Where::Islands, light(), Shape::Tree, 4.0),
        ]
    };
    let one = supports(table(), rules(), 1);
    let eight = supports(table(), rules(), 8);
    assert!(!one.0.trees.is_empty());
    assert_eq!(one, eight);
}

#[test]
fn a_support_on_a_sharp_point_holds_its_island() {
    // A pin that hangs straight down, and one whose point reaches out to the side.
    let points = [Vec3::new(5.0, 5.0, 8.0), Vec3::new(15.0, 5.0, 8.0)];
    for (point, out_mm) in points.into_iter().zip([0.0, 2.0]) {
        let mut mesh = Mesh::default();
        add_pin(&mut mesh, point, 0.4, 2.5);
        mesh.vertices[0].x -= out_mm;
        let rules = vec![
            rule(1, Where::Lowest, heavy(), Shape::Vertical, 4.0),
            rule(2, Where::Islands, light(), Shape::Tree, 4.0),
        ];
        let (set, _) = supports(mesh, rules, 2);
        let tips: Vec<u32> = set.rules.iter().map(|rule| rule.tips).collect();
        assert_eq!(tips, [1, 0], "a point {out_mm} mm out");
        assert!(set.rules.iter().all(|rule| rule.unreached.is_empty()));
    }
}

#[test]
fn a_wide_island_is_held_all_over_after_one_support() {
    // A level underside with one corner a little lower than the rest.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [20.0, 20.0, 12.0], false);
    mesh.vertices[0].z -= 0.01;
    let rules = vec![
        rule(1, Where::Lowest, heavy(), Shape::Vertical, 4.0),
        rule(2, Where::Islands, medium(), Shape::Tree, 4.0),
    ];
    let (set, _) = supports(mesh, rules, 2);
    assert_eq!(set.rules[0].tips, 1);
    assert!(set.rules[1].tips > 15, "{}", set.rules[1].tips);
    // The far corner is held, and the one with a support gets no second.
    let tips_near = |x: f64, y: f64, within_mm: f64| {
        set.tips
            .iter()
            .filter(|tip| tip.spot.at.truncate().distance(glam::DVec2::new(x, y)) < within_mm)
            .count()
    };
    assert!(tips_near(20.0, 20.0, 1.0) > 0);
    assert_eq!(tips_near(0.0, 0.0, 2.0), 1);
}

#[test]
fn a_spot_without_room_is_listed_beside_a_support_on_its_island() {
    // A floating strip over a block that leaves no room under its right half.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [20.0, 2.0, 11.0], false);
    add_box(&mut mesh, [8.0, -1.0, 0.0], [21.0, 3.0, 9.9], false);
    let rules = vec![rule(1, Where::Islands, medium(), Shape::Tree, 4.0)];
    let (set, _) = supports(mesh, rules, 2);
    assert!(set.rules[0].tips > 0);
    let unreached = &set.rules[0].unreached;
    assert!(
        unreached.iter().any(|spot| spot.spot.at.x > 17.0),
        "{unreached:?}"
    );
}

#[test]
fn a_spot_without_room_leaves_its_neighbours_to_be_tried() {
    // Two small ledges on a wall. Under the lower one a block leaves no room.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 0.0], [5.0, 4.5, 20.0], false);
    add_box(&mut mesh, [4.9, 0.0, 10.0], [6.5, 2.0, 11.0], false);
    add_box(&mut mesh, [4.9, 0.0, 0.0], [8.0, 2.0, 9.9], false);
    add_box(&mut mesh, [4.9, 2.5, 10.5], [6.5, 4.5, 11.5], false);
    let rules = vec![rule(1, OVERHANGS, medium(), Shape::Tree, 4.0)];
    let (set, _) = supports(mesh, rules, 2);
    assert!(
        set.tips.iter().any(|tip| tip.spot.at.y > 2.4),
        "{:?}",
        set.rules
    );
}

/// A ledge of 40 x 20 mm, its underside 15 mm up, on a post that stands 2 mm in from one end and
/// cuts a corner of 2 x 5 mm off it.
fn ledge() -> Mesh {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 15.0], [40.0, 20.0, 17.0], false);
    add_box(&mut mesh, [36.0, 0.0, 0.0], [38.0, 5.0, 15.5], false);
    mesh
}

/// The places a support or a fin of `set` holds, millimetres in plate coordinates.
fn held(set: &SupportSet) -> Vec<Vec3> {
    let tips = set.trees.iter().flat_map(|tree| {
        let nodes = tree.nodes().iter();
        nodes.filter_map(|node| node.point.map(|_| node.position))
    });
    tips.chain(set.fins.iter().flat_map(fins::contacts))
        .collect()
}

/// The cells of the overhangs of `mesh` raised 5 mm.
fn overhang_cells(mesh: Mesh) -> Vec<Vec3> {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "find", move |context| {
        let mesh = Arc::new(mesh);
        let solid = Solid {
            mesh: &mesh,
            to_plate: DAffine3::from_translation(DVec3::new(0.0, 0.0, 5.0)),
            skin: None,
            paint: None,
            size: DVec3::ONE,
        };
        let ask = Ask {
            place: OVERHANGS,
            spacing_mm: 4.0,
            inset_mm: 0.175,
            height_mm: [0.0, f32::INFINITY],
            area_mm2: [0.0, f32::INFINITY],
            sheets: true,
        };
        find(&[solid], 0.05, &[ask], context)
    });
    let TaskEnd::Done(Ok(finds)) = task.wait() else {
        panic!("the layers are read");
    };
    finds.sheets[0].iter().flat_map(Sheet::cells).collect()
}

/// Fails unless every wall of `set` keeps the distance of Medium from every trunk and branch.
fn assert_apart(set: &SupportSet) {
    let busy = fins::busy(set);
    assert!(!busy.walls.is_empty() && !busy.sticks.is_empty());
    for fin in &set.fins {
        for piece in &fin.pieces {
            for pair in piece.stations.windows(2) {
                let [from, to] = [pair[0].top, pair[1].top];
                let way = (to - from).truncate();
                for stick in &busy.sticks {
                    for step in 0..=100 {
                        let at = stick.from.lerp(stick.to, step as f32 / 100.0);
                        let share = (at.truncate() - from.truncate()).dot(way)
                            / way.length_squared().max(f32::MIN_POSITIVE);
                        let on = from.lerp(to, share.clamp(0.0, 1.0));
                        let beside = at.truncate().distance(on.truncate()) - piece.foot_mm / 2.0;
                        let apart = beside.max(0.0).hypot((at.z - on.z).max(0.0)) - stick.radius_mm;
                        // Trunks are looked for at points 0.5 mm apart along a wall, which
                        // lets one be 0.025 mm nearer between two of them.
                        assert!(apart >= 0.6 - 0.025, "a trunk {apart} from a wall at {on}");
                    }
                }
            }
        }
    }
}

#[test]
fn fins_hold_a_ledge_and_supports_the_rest() {
    let fin = rule(1, OVERHANGS, medium(), Shape::Fin, 4.0);
    let (set, _) = supports(ledge(), vec![fin], 2);
    assert!(!set.fins.is_empty());
    assert_eq!(set.rules[0].fins, set.fins.len() as u32);
    assert!(set.rules[0].fin_layer_mm2 > 0.0);
    // Tips are in imported coordinates, as the ledge is.
    let corner = set
        .tips
        .iter()
        .any(|tip| tip.spot.at.x > 38.0 && tip.spot.at.y < 5.0);
    assert!(corner, "{:?}", set.tips);
    assert!(set.rules[0].unreached.is_empty(), "{:?}", set.rules[0]);
    // The spots of a rule leave a few cells at the rim farther than 3 mm from all of them, so a
    // cell may be bare only where tips alone leave it bare too.
    let tips_alone = rule(1, OVERHANGS, medium(), Shape::Tree, 4.0);
    let (tips_alone, _) = supports(ledge(), vec![tips_alone], 2);
    let near = |set: &SupportSet, cell: Vec3| held(set).iter().any(|at| at.distance(cell) <= 3.0);
    for cell in overhang_cells(ledge()) {
        assert!(
            near(&set, cell) || !near(&tips_alone, cell),
            "nothing holds {cell}"
        );
    }
}

#[test]
fn a_later_rule_leaves_a_fin_alone() {
    let over = |number, shape| rule(number, OVERHANGS, medium(), shape, 4.0);
    let (set, _) = supports(ledge(), vec![over(1, Shape::Fin), over(2, Shape::Tree)], 2);
    let (tips_alone, _) = supports(ledge(), vec![over(1, Shape::Tree)], 2);
    assert!(!set.fins.is_empty());
    assert!(set.rules[0].tips < tips_alone.rules[0].tips / 4);
    assert_eq!(set.rules[1].tips, 0);
}

#[test]
fn trunks_and_fins_keep_apart() {
    let rim = Where::Edges {
        overhangs: true,
        islands: false,
        from_deg: 45.0,
        to_deg: 90.0,
    };
    let tips = rule(1, rim, medium(), Shape::Tree, 12.0);
    let fin = |number| rule(number, OVERHANGS, medium(), Shape::Fin, 4.0);
    let (set, _) = supports(ledge(), vec![tips, fin(2)], 2);
    assert!(set.rules[0].tips > 0 && set.rules[1].fins > 0);
    assert_apart(&set);

    // A pin hangs from the middle of the ledge, between where fins run.
    let mut pinned = ledge();
    add_pin(&mut pinned, Vec3::new(20.0, 10.0, 11.0), 0.4, 4.5);
    let islands = rule(2, Where::Islands, medium(), Shape::Tree, 4.0);
    let (set, _) = supports(pinned, vec![fin(1), islands], 2);
    assert!(set.rules[0].fins > 0 && set.rules[1].tips > 0);
    assert_apart(&set);
}

#[test]
fn one_and_eight_workers_give_the_same_fins() {
    let rules = || {
        vec![
            rule(1, OVERHANGS, medium(), Shape::Fin, 4.0),
            rule(2, Where::Islands, light(), Shape::Tree, 4.0),
        ]
    };
    let one = supports(ledge(), rules(), 1);
    let eight = supports(ledge(), rules(), 8);
    assert!(!one.0.fins.is_empty());
    assert_eq!(one, eight);
}

#[test]
fn a_fin_leaves_room_for_the_tree_of_a_place_beside_it() {
    // A shelf 30 mm up, held by a wall at its end, and under it a low block whose face towards
    // -y leans a little over, so near a row of fins that a trunk under its foot has no room.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 30.0], [30.0, 12.0, 32.0], false);
    add_box(&mut mesh, [28.0, 0.0, 0.0], [34.0, 12.0, 30.5], false);
    let first = mesh.vertices.len();
    add_box(&mut mesh, [10.0, 7.8, 4.0], [18.0, 10.8, 10.0], false);
    for corner in &mut mesh.vertices[first..] {
        if corner.y == 7.8 {
            corner.y -= (corner.z - 4.0) * 0.1;
        }
    }
    let (set, _) = supports(mesh, vec![rule(1, OVERHANGS, medium(), Shape::Fin, 4.0)], 2);
    assert!(!set.fins.is_empty());
    assert!(set.rules[0].unreached.is_empty(), "{:?}", set.rules[0]);
    assert_eq!(set.tips.len(), set.rules[0].tips as usize);
}

#[test]
fn a_joined_fin_holds_the_island_it_joins() {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [20.0, 5.0, 12.0], false);
    let joined = SupportType {
        tines: false,
        ..medium()
    };
    let islands = |number, shape| rule(number, Where::Islands, joined.clone(), shape, 4.0);
    let (set, _) = supports(
        mesh,
        vec![islands(1, Shape::Fin), islands(2, Shape::Tree)],
        2,
    );
    assert!(!set.fins.is_empty());
    assert!(set.tips.is_empty(), "{:?}", set.tips);
}

#[test]
fn rows_of_fins_hold_a_strip_too_wide_for_one_line() {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [20.0, 8.0, 12.0], false);
    let islands = |number, shape| rule(number, Where::Islands, medium(), shape, 4.0);
    let (set, _) = supports(
        mesh,
        vec![islands(1, Shape::Fin), islands(2, Shape::Tree)],
        2,
    );
    assert!(!set.fins.is_empty());
    assert!(set.tips.is_empty(), "{:?}", set.tips);
}

#[test]
fn a_support_stands_between_fins_without_a_raft() {
    // A wide ledge with a pin that hangs from its middle, between two rows of fins 4 mm apart,
    // whose strips on the plate are higher than the foot of the pin's support.
    let mut pinned = Mesh::default();
    add_box(&mut pinned, [0.0, 0.0, 15.0], [28.0, 40.0, 17.0], false);
    add_box(&mut pinned, [28.0, 0.0, 0.0], [30.0, 40.0, 17.0], false);
    add_pin(&mut pinned, Vec3::new(14.0, 20.0, 11.0), 0.4, 4.5);
    let low_footed = SupportType {
        foot_height_mm: 0.6,
        ..light()
    };
    let rules = vec![
        rule(1, OVERHANGS, medium(), Shape::Fin, 4.0),
        rule(2, Where::Islands, low_footed, Shape::Tree, 4.0),
    ];
    // Where the trunks under the ledge stand, seen from above.
    let under = |raft| {
        let (set, _) = supports_on(raft, pinned.clone(), rules.clone(), 2);
        assert!(set.rules[0].fins > 0 && set.rules[1].tips > 0);
        let feet = set.trees.iter().map(|tree| tree.landing().base.truncate());
        feet.filter(|foot| foot.x < 27.0).collect::<Vec<_>>()
    };
    assert_eq!(under(Raft::None), under(Raft::Plate { thickness_mm: 1.0 }));
}

#[test]
fn a_bare_cell_without_a_stand_is_listed() {
    // A ledge held by a wall at one end, over a small block that leaves no room under it. Fins
    // and spots leave a few cells over the block that nothing holds.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [24.0, 12.0, 12.0], false);
    add_box(&mut mesh, [22.0, 0.0, 0.0], [28.0, 12.0, 10.5], false);
    add_box(&mut mesh, [10.0, 4.5, 0.0], [14.0, 8.5, 9.9], false);
    let (set, _) = supports(mesh, vec![rule(1, OVERHANGS, medium(), Shape::Fin, 4.0)], 2);
    assert!(!set.fins.is_empty());
    assert!(!set.rules[0].unreached.is_empty(), "{:?}", set.rules[0]);
}

/// Adds to `set`, under a level face 30 mm up, a tip of `maker` at `x` with a support of `size`.
fn add_tip(
    set: &mut SupportSet,
    x: f64,
    size: SupportType,
    maker: Maker,
    model: &ModelParts,
    placed: &Placed<'_>,
    task: &TaskContext,
) {
    let spot = Spot {
        at: DVec3::new(x, 0.0, 30.0),
        facing: DVec3::NEG_Z,
        origin: 0,
    };
    let group = rule(1, OVERHANGS, size, Shape::Tree, 4.0).group;
    crate::edit::add(set, spot, group, maker, model, placed, task)
        .expect("not cancelled")
        .expect("room for a support");
}

#[test]
fn a_rules_support_that_carries_another_stays_beside_one_added_by_hand() {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "rules", |task| {
        let mut mesh = Mesh::default();
        add_box(&mut mesh, [-20.0, -20.0, 30.0], [20.0, 20.0, 32.0], false);
        let mesh = Arc::new(mesh);
        let tree = Arc::new(SurfaceTree::new(&mesh, task).expect("not cancelled"));
        let model = ModelParts {
            parts: vec![(mesh, tree, DAffine3::IDENTITY, true)],
            frame: DAffine3::IDENTITY,
        };
        let clearances = Clearances::default();
        let placed = Placed::new(&model, &clearances);
        let mut set = SupportSet {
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
        let ruled = Maker::Rule { pass: 0, rule: 1 };
        let hand = Maker::Hand { pass: 0, edit: 1 };
        add_tip(&mut set, 0.0, heavy(), ruled, &model, &placed, task);
        add_tip(&mut set, 1.5, heavy(), hand, &model, &placed, task);
        assert_eq!(held_by_hand(&set, &[]), [0]);

        add_tip(&mut set, -4.0, light(), ruled, &model, &placed, task);
        assert!(set.trees[2].landing().on_support, "nothing is carried");
        assert_eq!(held_by_hand(&set, &[]), [0; 0]);
    });
    assert!(matches!(task.wait(), TaskEnd::Done(())), "the test failed");
}
