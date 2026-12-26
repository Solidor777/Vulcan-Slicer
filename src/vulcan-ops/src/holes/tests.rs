// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec3, Vec3};
use vulcan_geom::anchor::AnchorState;
use vulcan_graph::scene::{CUT, HOLES, HOLLOW, IMPORT, OTHER_PIECE, steps_of};
use vulcan_graph::{BodyRole, Item, ObjectId, ParamValues, Value, built_in_name as name};

use crate::made::tests::{Rig, cuboid, volume};

/// A round hole 3 mm wide whose mouth is at `at` on a surface facing `facing`.
fn hole(number: u32, at: DVec3, facing: DVec3, plug: bool) -> Item {
    let values = [
        (
            "spot",
            Value::Spot {
                at,
                facing,
                origin: 0,
            },
        ),
        ("width", Value::mm(3.0)),
        ("round", Value::Bool(true)),
        ("sides", Value::Int(6)),
        ("plug", Value::Bool(plug)),
    ];
    Item {
        number,
        kind: name("hole"),
        on: true,
        values: values
            .map(|(id, value)| (name(id), value))
            .into_iter()
            .collect::<ParamValues>(),
    }
}

/// A hole in the middle of the top of the cube.
fn top(number: u32, plug: bool) -> Item {
    hole(number, DVec3::new(10.0, 10.0, 20.0), DVec3::Z, plug)
}

/// A 20 mm cube with its Import.
fn cube(rig: &mut Rig) -> (ObjectId, ObjectId) {
    rig.model(cuboid(Vec3::ZERO, Vec3::splat(20.0)))
}

fn roles(rig: &Rig, model: ObjectId, step: ObjectId) -> Vec<BodyRole> {
    let bodies = rig.bodies(model, step);
    bodies.bodies.iter().map(|body| body.role).collect()
}

fn drain(rig: &mut Rig, model: ObjectId, after: ObjectId, holes: Vec<Item>) -> ObjectId {
    rig.step(model, after, HOLES, &[("holes", Value::Items(holes))])
}

#[test]
fn a_hole_drains_a_hollow_with_a_pattern() {
    let mut rig = Rig::new();
    let (model, import) = cube(&mut rig);
    let grid = Value::Choice("grid".to_owned());
    let hollow = rig.step(model, import, HOLLOW, &[("pattern", grid)]);
    assert_eq!(
        roles(&rig, model, hollow),
        [BodyRole::Part, BodyRole::Cavity, BodyRole::Infill]
    );
    let holes = drain(&mut rig, model, hollow, vec![top(1, false)]);
    assert_eq!(roles(&rig, model, holes), [BodyRole::Part]);
    assert!(volume(&rig.bodies(model, holes)) < volume(&rig.bodies(model, hollow)));
    assert_eq!(rig.evaluator.state(model, holes).facts, "1 hole");
}

#[test]
fn a_hole_that_meets_no_cavity_is_named() {
    let mut rig = Rig::new();
    let (model, import) = cube(&mut rig);
    let hollow = rig.step(model, import, HOLLOW, &[]);
    // The second hole goes down through the wall of the hollow, past the cavity.
    let past = hole(2, DVec3::new(1.0, 1.0, 20.0), DVec3::Z, false);
    let holes = drain(&mut rig, model, hollow, vec![top(1, false), past]);
    let state = rig.evaluator.state(model, holes);
    let [warning] = &state.warnings[..] else {
        panic!("one warning: {:?}", state.warnings);
    };
    assert_eq!(warning.key().to_string(), "ops.hole_meets_no_cavity");
    assert_eq!(warning.args().get(&name("hole")), Some(&Value::Int(2)));
    assert_eq!(state.facts, "1 hole");
}

#[test]
fn a_hole_follows_a_moved_surface_and_a_gone_one_is_lost() {
    let mut rig = Rig::new();
    let (model, import) = cube(&mut rig);
    let hollow = rig.step(model, import, HOLLOW, &[]);
    let side = hole(2, DVec3::new(20.0, 10.0, 10.0), DVec3::X, false);
    let holes = drain(&mut rig, model, hollow, vec![top(1, false), side]);
    let states = |rig: &Rig| {
        let places = rig.evaluator.state(model, holes).places;
        places
            .iter()
            .map(|place| (place.item, place.state))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        states(&rig),
        [(1, AnchorState::Held), (2, AnchorState::Held)]
    );

    // The mesh comes into the store with a model of its own.
    let taller = cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 20.25));
    let hash = taller.hash();
    rig.model(taller);
    let import_setting = rig
        .editor
        .document()
        .object(import)
        .unwrap()
        .kind()
        .to_string();
    assert_eq!(import_setting, IMPORT);
    rig.set(import, "mesh", Value::Mesh(hash));
    assert_eq!(
        states(&rig),
        [
            (1, AnchorState::Moved { by_mm: 0.25 }),
            (2, AnchorState::Held)
        ]
    );

    // A cut takes the side of the second hole away.
    let at = Value::Point3(DVec3::new(19.0, 0.0, 0.0));
    let along_x = Value::Point3(DVec3::X);
    let this = Value::Choice("this".to_owned());
    rig.step(
        model,
        import,
        CUT,
        &[("at", at), ("normal", along_x), ("keep", this)],
    );
    assert_eq!(
        states(&rig),
        [
            (1, AnchorState::Moved { by_mm: 0.25 }),
            (2, AnchorState::Lost)
        ]
    );
    assert_eq!(rig.evaluator.state(model, holes).facts, "1 hole");
}

#[test]
fn the_plugs_are_the_other_piece() {
    let mut rig = Rig::new();
    let (model, import) = cube(&mut rig);
    let hollow = rig.step(model, import, HOLLOW, &[]);
    let holes = drain(&mut rig, model, hollow, vec![top(1, true)]);
    assert_eq!(rig.evaluator.state(model, holes).facts, "1 hole, 1 plug");
    let plug = rig.other_model(model, holes);
    let steps = steps_of(rig.editor.document(), plug);
    let other = steps.iter().any(|&step| {
        let object = rig.editor.document().object(step).unwrap();
        object.kind().to_string() == OTHER_PIECE
    });
    assert!(other);
    let last = *steps.last().unwrap();
    assert_eq!(roles(&rig, plug, last), [BodyRole::Part]);
    // A 3 mm hole less the gap, through a wall of about 2 mm.
    let plug = volume(&rig.bodies(plug, last));
    assert!((10.0..16.0).contains(&plug), "{plug}");
}

#[test]
fn a_hole_is_drilled_where_the_space_behind_the_wall_is_open() {
    let mut rig = Rig::new();
    let (model, import) = cube(&mut rig);
    let hollow = rig.step(model, import, HOLLOW, &[]);
    let first = drain(&mut rig, model, hollow, vec![top(1, false)]);
    let side = hole(2, DVec3::new(20.0, 10.0, 10.0), DVec3::X, false);
    let second = drain(&mut rig, model, first, vec![side]);

    // The lower half of a hollow cube is a cup: a hole in its floor leads to its open mouth.
    let (cup, import) = cube(&mut rig);
    let hollow = rig.step(cup, import, HOLLOW, &[]);
    let at = Value::Point3(DVec3::new(0.0, 0.0, 10.0));
    let keep = Value::Choice("this".to_owned());
    let cut = rig.step(cup, hollow, CUT, &[("at", at), ("keep", keep)]);
    let floor = hole(3, DVec3::new(10.0, 10.0, 0.0), DVec3::NEG_Z, false);
    let vent = drain(&mut rig, cup, cut, vec![floor]);

    for (model, before, after) in [(model, first, second), (cup, cut, vent)] {
        let state = rig.evaluator.state(model, after);
        assert!(state.warnings.is_empty(), "{:?}", state.warnings);
        assert_eq!(state.facts, "1 hole");
        let gone = volume(&rig.bodies(model, before)) - volume(&rig.bodies(model, after));
        assert!((10.0..20.0).contains(&gone), "{gone}");
    }
}
