// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceTree;
use vulcan_graph::scene::{BOOLEAN, HOLES, HOLLOW, PLACE};
use vulcan_graph::{BodyRole, Item, ObjectId, ParamValues, Value, built_in_name};
use vulcan_shape::solid::Solid;
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use crate::made::tests::{Rig, cuboid, placed, prism, volume};

/// A block with a peg through it, taken out of it with 0.2 mm clearance.
struct Holed {
    rig: Rig,
    block: ObjectId,
    peg_place: ObjectId,
    subtract: ObjectId,
}

/// The peg, which stands out of the block on both ends.
fn peg() -> Mesh {
    prism(Vec3::new(10.0, 10.0, -2.0), 3.0, 14.0, 16)
}

/// Numbers of the imported faces that no step of the tests gets.
const BLOCK: u32 = 900;
const PEG: u32 = 901;

fn holed() -> Holed {
    let mut rig = Rig::new();
    let block = cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 10.0));
    let block = block.with_origins(vec![BLOCK; 12]);
    let (block, import) = rig.model(block);
    let (other, other_import) = rig.model(peg().with_origins(vec![PEG; 60]));
    let peg_place = rig.step(other, other_import, PLACE, &[]);
    let subtract = rig.step(
        block,
        import,
        BOOLEAN,
        &[
            ("clearance", Value::mm(0.2)),
            ("with", Value::Ref(Some(other))),
        ],
    );
    Holed {
        rig,
        block,
        peg_place,
        subtract,
    }
}

/// The corners and the middle of every face of the hole.
fn hole_points(mesh: &Mesh, mark: u32) -> Vec<DVec3> {
    let mut points = Vec::new();
    for face in (0..mesh.faces.len()).filter(|&face| mesh.origin(face) == mark) {
        let corners = mesh.corners(face).map(|corner| corner.as_dvec3());
        points.extend(corners);
        points.push((corners[0] + corners[1] + corners[2]) / 3.0);
    }
    assert!(!points.is_empty());
    points
}

#[test]
fn a_peg_placed_in_its_hole_touches_nothing() {
    let holed = holed();
    let bodies = holed.rig.bodies(holed.block, holed.subtract);
    let part = placed(&bodies, BodyRole::Part);
    let points = hole_points(&part, holed.rig.mark(holed.subtract));
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "test.peg", move |context| {
        let block = Solid::of(0, &[&part], context).unwrap();
        let peg = peg();
        let tool = Solid::of(1, &[&peg], context).unwrap();
        assert!(block.intersect(&tool, context).unwrap().is_empty());
        let tree = SurfaceTree::new(&peg, context).unwrap();
        for point in points {
            let near = tree.nearest(&peg, point, 1.0, None, None).unwrap();
            let gap = near.distance_mm;
            assert!((0.2 - 1e-5..=0.23).contains(&gap), "{gap} at {point}");
        }
    });
    assert!(matches!(task.wait(), TaskEnd::Done(())));
}

#[test]
fn the_hole_follows_the_peg() {
    let mut holed = holed();
    let middle = |holed: &Holed| {
        let bodies = holed.rig.bodies(holed.block, holed.subtract);
        let part = placed(&bodies, BodyRole::Part);
        let points = hole_points(&part, holed.rig.mark(holed.subtract));
        let low = points.iter().copied().reduce(DVec3::min).unwrap();
        let high = points.iter().copied().reduce(DVec3::max).unwrap();
        (low + high) / 2.0
    };
    let before = middle(&holed);
    let along_x = Value::Point3(DVec3::new(3.0, 0.0, 0.0));
    holed.rig.set(holed.peg_place, "move", along_x);
    let moved = middle(&holed) - before;
    assert!(moved.distance(DVec3::new(3.0, 0.0, 0.0)) < 0.01, "{moved}");
}

#[test]
fn join_and_intersect_give_their_volumes() {
    let mut rig = Rig::new();
    let (cube, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(10.0)));
    let (other, _) = rig.model(cuboid(
        Vec3::new(5.0, 0.0, 0.0),
        Vec3::new(15.0, 10.0, 10.0),
    ));
    let boolean = rig.step(
        cube,
        import,
        BOOLEAN,
        &[
            ("do", Value::Choice("join".to_owned())),
            ("with", Value::Ref(Some(other))),
        ],
    );
    assert!((volume(&rig.bodies(cube, boolean)) - 1500.0).abs() < 0.01);
    rig.set(boolean, "do", Value::Choice("intersect".to_owned()));
    assert!((volume(&rig.bodies(cube, boolean)) - 500.0).abs() < 0.01);
}

#[test]
fn the_faces_of_a_hole_carry_the_steps_number() {
    let holed = holed();
    let mark = holed.rig.mark(holed.subtract);
    let bodies = holed.rig.bodies(holed.block, holed.subtract);
    let part = placed(&bodies, BodyRole::Part);
    let (mut outer, mut hole) = (0, 0);
    for face in 0..part.faces.len() {
        // The faces of the block lie in its outer planes, those of the hole between them.
        let corners = part.corners(face);
        let on_block = [
            (0, 0.0),
            (0, 20.0),
            (1, 0.0),
            (1, 20.0),
            (2, 0.0),
            (2, 10.0),
        ]
        .iter()
        .any(|&(axis, at): &(usize, f32)| corners.iter().all(|c| c[axis] == at));
        if on_block {
            assert_eq!(part.origin(face), BLOCK);
            outer += 1;
        } else {
            assert_eq!(part.origin(face), mark);
            hole += 1;
        }
    }
    assert!(outer > 0 && hole > 0);
}

#[test]
fn a_cutter_with_a_missing_triangle_still_cuts() {
    let mut rig = Rig::new();
    let (cube, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(20.0)));
    let mut open = cuboid(Vec3::splat(5.0), Vec3::splat(25.0));
    open.faces.pop();
    let (cutter, _) = rig.model(open);
    let boolean = rig.step(cube, import, BOOLEAN, &[("with", Value::Ref(Some(cutter)))]);
    let left = volume(&rig.bodies(cube, boolean));
    assert!((left - (8000.0 - 3375.0)).abs() < 0.01, "{left}");
    let warnings = rig.evaluator.state(cube, boolean).warnings;
    let keys: Vec<String> = warnings.iter().map(|one| one.key().to_string()).collect();
    assert_eq!(keys, ["ops.cutter_repaired"]);
}

/// A closed hollow prism of `sides` through the block.
fn hollow_cutter(sides: u32) -> Mesh {
    let mut outer = prism(Vec3::new(0.5, 0.5, -0.11), 0.22, 0.32, sides);
    let inner = prism(Vec3::new(0.5, 0.5, -0.1), 0.2, 0.3, sides);
    let base = outer.vertices.len() as u32;
    outer.vertices.extend(inner.vertices);
    let turned = inner.faces.iter().map(|&[a, b, c]| [a, c, b]);
    outer
        .faces
        .extend(turned.map(|face| face.map(|corner| base + corner)));
    Mesh::new(outer.vertices, outer.faces)
}

#[test]
fn a_hollow_cutter_leaves_no_core_in_the_hole() {
    // 208 sides are too many faces for the exact way of making the cutter larger.
    for (sides, clearance) in [(16, 0.0), (16, 0.1), (208, 0.1)] {
        let mut rig = Rig::new();
        let (block, import) = rig.model(cuboid(Vec3::ZERO, Vec3::new(1.0, 1.0, 0.1)));
        let (other, _) = rig.model(hollow_cutter(sides));
        let settings = [
            ("clearance", Value::mm(clearance)),
            ("with", Value::Ref(Some(other))),
        ];
        let subtract = rig.step(block, import, BOOLEAN, &settings);
        let bodies = rig.bodies(block, subtract);
        // The hole is cut, and nothing stands in it: neither the core nor a face round it.
        assert!(volume(&bodies) < 0.095, "{sides} sides, {clearance} mm");
        for body in &bodies.bodies {
            for corner in &body.mesh.vertices {
                let off = corner.truncate().distance(Vec2::splat(0.5));
                assert!(off > 0.21, "{sides} sides, {clearance} mm: {corner}");
            }
        }
    }
}

/// A drain hole 3 mm wide whose mouth is at `at`, on a face that looks up.
fn drain_hole(at: DVec3) -> Item {
    let spot = Value::Spot {
        at,
        facing: DVec3::Z,
        origin: 0,
    };
    let values = [
        ("spot", spot),
        ("width", Value::mm(3.0)),
        ("round", Value::Bool(true)),
        ("sides", Value::Int(6)),
        ("plug", Value::Bool(false)),
    ];
    Item {
        number: 1,
        kind: built_in_name("hole"),
        on: true,
        values: values
            .map(|(id, value)| (built_in_name(id), value))
            .into_iter()
            .collect::<ParamValues>(),
    }
}

#[test]
fn a_cutter_that_is_hollowed_and_drilled_leaves_nothing_in_its_socket() {
    let mut rig = Rig::new();
    let (block, import) = rig.model(cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 10.0)));
    let (cutter, cutter_import) = rig.model(cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 20.0)));
    let moved = Value::Point3(DVec3::new(5.0, 5.0, -5.0));
    rig.step(cutter, cutter_import, PLACE, &[("move", moved)]);
    let settings = [("with", Value::Ref(Some(cutter)))];
    let subtract = rig.step(block, import, BOOLEAN, &settings);
    let solid = rig.bodies(block, subtract);

    let hollow = rig.step(cutter, cutter_import, HOLLOW, &[]);
    let holes = Value::Items(vec![drain_hole(DVec3::new(5.0, 5.0, 20.0))]);
    rig.step(cutter, hollow, HOLES, &[("holes", holes)]);
    let drilled = rig.bodies(block, subtract);

    let left = volume(&drilled);
    assert!((left - 3000.0).abs() < 0.01, "{left}");
    // The socket is not made again.
    assert!(Arc::ptr_eq(&solid.bodies[0].mesh, &drilled.bodies[0].mesh));
}
