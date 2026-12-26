// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::{DAffine3, DVec2, DVec3, Vec2, Vec3};
use vulcan_geom::outlines::{CutPlan, PlateSpot, SkinToCut, SolidToCut};
use vulcan_geom::skin::Skin;
use vulcan_geom::{INSIDE, Mesh};
use vulcan_graph::scene::{BOOLEAN, CUT, EDIT_SUPPORTS, HOLLOW, SKIN, SUPPORTS};
use vulcan_graph::step::StepType;
use vulcan_graph::{
    BodyRole, Item, ObjectId, ParamName, ParamValues, Value, built_in_name as name,
};
use vulcan_support::EditState;
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use crate::edit_supports::EditSupportsStep;
use crate::made::tests::{Rig, cuboid, prism};
use crate::supports::SupportsStep;

/// A new item of kind `kind` of the list setting `setting` of `step`, numbered `number`.
fn item(
    step: &dyn StepType,
    setting: &str,
    kind: &str,
    number: u32,
    given: &[(&str, Value)],
) -> Item {
    let def = step.schema().params.get(&name(setting)).unwrap();
    let given: ParamValues = given
        .iter()
        .map(|(id, value)| (name(id), value.clone()))
        .collect();
    let mut item = def
        .ty
        .new_item(&ParamName::new(kind).unwrap(), &given, &[])
        .unwrap();
    item.number = number;
    item
}

fn spot(at: DVec3) -> Value {
    Value::Spot {
        at,
        facing: DVec3::NEG_Z,
        origin: 0,
    }
}

/// A Supports step after `after` with one rule of kind `rule` and `paint`.
fn supports_step(
    rig: &mut Rig,
    model: ObjectId,
    after: ObjectId,
    rule: &str,
    paint: Vec<Item>,
) -> ObjectId {
    let spacing = [("spacing", Value::mm(2.0))];
    let medium = [("name", Value::Text("Medium".to_owned()))];
    let settings = [
        (
            "rules",
            Value::Items(vec![item(&SupportsStep, "rules", rule, 1, &spacing)]),
        ),
        (
            "types",
            Value::Items(vec![item(&SupportsStep, "types", "type", 1, &medium)]),
        ),
        ("paint", Value::Items(paint)),
    ];
    rig.step(model, after, SUPPORTS, &settings)
}

/// A stroke of width 8 mm that stands at one place of the underside.
fn stroke(at: DVec3) -> Item {
    let spots = Value::List(vec![spot(at)]);
    item(
        &SupportsStep,
        "paint",
        "stroke",
        1,
        &[("spots", spots), ("size", Value::mm(8.0))],
    )
}

/// A slab with a peg's hole taken out of it, after `after`.
fn drain(rig: &mut Rig, model: ObjectId, after: ObjectId, middle: Vec3) -> ObjectId {
    let (tool, _) = rig.model(prism(middle, 3.0, 6.0, 16));
    rig.step(model, after, BOOLEAN, &[("with", Value::Ref(Some(tool)))])
}

/// A table top of 20 x 20 x 2 mm, its underside 8 mm up, on one leg in its middle.
fn table() -> vulcan_geom::Mesh {
    let mut top = cuboid(Vec3::new(0.0, 0.0, 8.0), Vec3::new(20.0, 20.0, 10.0));
    let leg = cuboid(Vec3::new(9.0, 9.0, 0.0), Vec3::new(11.0, 11.0, 8.5));
    let base = top.vertices.len() as u32;
    top.vertices.extend(leg.vertices);
    top.faces.extend(
        leg.faces
            .iter()
            .map(|face| face.map(|corner| base + corner)),
    );
    top
}

/// A list of support types that holds the one the rules start with.
fn types() -> Value {
    let medium = [("name", Value::Text("Medium".to_owned()))];
    Value::Items(vec![item(&SupportsStep, "types", "type", 1, &medium)])
}

#[test]
fn a_tip_beside_a_new_hole_stays_outside_or_is_lost() {
    let mut rig = Rig::new();
    let (slab, import) = rig.model(cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 4.0)));
    // The hole has its middle at (10, 10) and a radius of 3 mm.
    let beside = DVec3::new(13.3, 10.0, 0.0);
    let add = |number, at| {
        item(
            &EditSupportsStep,
            "edits",
            "add",
            number,
            &[("spot", spot(at))],
        )
    };
    let edits = Value::Items(vec![add(1, beside), add(2, DVec3::new(10.0, 10.0, 0.0))]);
    let settings = [("edits", edits), ("types", types())];
    let edit = rig.step(slab, import, EDIT_SUPPORTS, &settings);
    drain(&mut rig, slab, import, Vec3::new(10.0, 10.0, -1.0));

    let bodies = rig.bodies(slab, edit);
    let set = &bodies.supports.as_ref().unwrap().set;
    let [first, second] = [set.edits[0].state, set.edits[1].state];
    assert!(matches!(first, EditState::Held | EditState::Moved { .. }));
    assert!(matches!(second, EditState::Lost { .. }), "{second:?}");
    let [tip] = &set.tips[..] else {
        panic!("one tip is left: {:?}", set.tips);
    };
    assert_eq!(tip.spot.origin, 0);
    assert!(tip.spot.at.distance(beside) < 0.5);
}

#[test]
fn a_painted_rule_supports_only_the_paint() {
    let mut rig = Rig::new();
    let (model, import) = rig.model(table());
    let paint = vec![stroke(DVec3::new(5.0, 5.0, 8.0))];
    let supported = supports_step(&mut rig, model, import, "painted", paint);
    let bodies = rig.bodies(model, supported);
    let tips = &bodies.supports.as_ref().unwrap().set.tips;
    assert!(!tips.is_empty());
    for tip in tips {
        let off = tip.spot.at.truncate().distance(DVec2::splat(5.0));
        assert!(off <= 4.5, "{}", tip.spot.at);
    }
}

/// The points of the outlines of `mesh` with `skin` at the height `at_mm`.
fn outline(mesh: Arc<Mesh>, skin: Arc<Skin>, at_mm: f32) -> Vec<Vec2> {
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "test.outline", move |context| {
        let solid = SolidToCut {
            mesh,
            shape: DAffine3::IDENTITY,
            places: vec![PlateSpot {
                turn: 0.0,
                shift: DVec2::ZERO,
            }],
            skin: Some(SkinToCut {
                skin,
                smooth_below_mm: 0.0,
            }),
        };
        CutPlan::new(vec![solid], &[at_mm], context)
            .unwrap()
            .outlines(0)
            .points
    });
    let TaskEnd::Done(points) = task.wait() else {
        panic!("the cut was neither cancelled nor broken");
    };
    points
}

#[test]
fn a_cut_model_keeps_its_skin_and_the_cut_is_smooth() {
    let mut rig = Rig::new();
    let (cube, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(10.0)));
    let skin = rig.step(cube, import, SKIN, &[]);
    let at = Value::Point3(DVec3::new(5.0, 0.0, 0.0));
    let normal = Value::Point3(DVec3::X);
    let cut = rig.step(cube, skin, CUT, &[("at", at), ("normal", normal)]);
    let bodies = rig.bodies(cube, cut);
    let body = &bodies.bodies[0];
    let points = outline(Arc::clone(&body.mesh), body.skin.clone().unwrap(), 5.03);
    // The piece runs from x = 0, an old side, to x = 5, the cut face.
    let along = |point: &&Vec2| point.y > 0.5 && point.y < 9.5;
    let (old, new): (Vec<&Vec2>, Vec<&Vec2>) =
        points.iter().filter(along).partition(|point| point.x < 2.5);
    assert!(old.iter().any(|point| point.x.abs() > 0.05));
    assert!(!new.is_empty());
    assert!(new.iter().all(|point| (point.x - 5.0).abs() < 1e-4));
}

#[test]
fn the_skin_fades_at_a_tip() {
    let mut rig = Rig::new();
    let (cube, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(10.0)));
    let skin = rig.step(cube, import, SKIN, &[]);
    let supported = supports_step(&mut rig, cube, skin, "islands", Vec::new());
    let bodies = rig.bodies(cube, supported);
    let set = &bodies.supports.as_ref().unwrap().set;
    let skin = bodies.bodies[0].skin.as_deref().unwrap();
    let smooth = Skin {
        calm: Vec::new(),
        ..skin.clone()
    };
    // Half the width of the tips of the type the rules start with, mm.
    let radius = set.types[0].tip_mm / 2.0;
    assert!(!set.tips.is_empty());
    let mut pushed = false;
    for tip in &set.tips {
        let middle = tip.spot.at.as_vec3();
        for x in -3_i8..=3 {
            for y in -3_i8..=3 {
                let at = middle + Vec3::new(f32::from(x), f32::from(y), 0.0) * (radius / 4.3);
                assert_eq!(skin.push_mm(0, at, Vec3::X), 0.0, "{at}");
                pushed |= smooth.push_mm(0, at, Vec3::X) != 0.0;
            }
        }
    }
    assert!(pushed);
}

#[test]
fn a_drained_hollow_has_no_skin_inside() {
    let mut rig = Rig::new();
    let (cube, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(10.0)));
    let hollow = rig.step(cube, import, HOLLOW, &[]);
    let drained = drain(&mut rig, cube, hollow, Vec3::new(5.0, 5.0, -2.0));
    let skin = rig.step(cube, drained, SKIN, &[]);
    let bodies = rig.bodies(cube, skin);
    let [part] = &bodies.bodies[..] else {
        panic!("the hole joins the cavity to the part");
    };
    assert_eq!(part.role, BodyRole::Part);
    let skin = part.skin.as_ref().unwrap();
    let inside = |face: &usize| part.mesh.origin(*face) & INSIDE != 0;
    let (inner, outer): (Vec<usize>, Vec<usize>) = (0..part.mesh.faces.len()).partition(inside);
    assert!(!inner.is_empty() && !outer.is_empty());
    assert!(inner.iter().all(|&face| !skin.faces.contains(face as u32)));
    assert!(outer.iter().all(|&face| skin.faces.contains(face as u32)));
}
