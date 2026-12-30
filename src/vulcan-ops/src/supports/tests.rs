// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the Supports step.

use glam::Vec3;
use vulcan_geom::FaceSet;
use vulcan_geom::skin::{Pattern, SkinSettings};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

#[path = "../../../vulcan-support/src/rules/tests/shapes.rs"]
mod shapes;
use shapes::{add_box, add_pin};

/// A list with one item of kind `kind` of the step's list setting `setting`.
fn one_item(setting: &str, kind: &str) -> Value {
    let def = SCHEMA
        .params
        .defs()
        .iter()
        .find(|def| def.name.as_str() == setting);
    let item =
        def.expect("the step has the setting")
            .ty
            .new_item(&name(kind), &ParamValues::new(), &[]);
    Value::Items(vec![item.expect("an item with its starting values")])
}

#[test]
fn a_spot_out_of_reach_is_listed() {
    // A closed box with a pin hanging from the ceiling inside it.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0], false);
    add_box(&mut mesh, [1.0, 1.0, 1.0], [9.0, 9.0, 9.0], true);
    let point = Vec3::new(5.0, 5.0, 6.0);
    add_pin(&mut mesh, point, 1.0, 3.5);
    let mut types = one_item("types", "type");
    let Value::Items(items) = &mut types else {
        unreachable!();
    };
    items[0]
        .values
        .insert(name("name"), Value::Text("Medium".to_owned()));
    let given = ParamValues::from([
        (name("rules"), one_item("rules", "lowest")),
        (name("types"), types),
        (name("on_model"), Value::Bool(false)),
    ]);
    let settings = SCHEMA.params.resolve(&given).expect("the settings fit");
    let input = Bodies {
        bodies: vec![Body {
            mesh: Arc::new(mesh),
            placement: DAffine3::IDENTITY,
            role: BodyRole::Part,
            skin: None,
        }],
        spare: Vec::new(),
        supports: None,
        frame: DAffine3::IDENTITY,
    };
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "supports", move |context| {
        support(&input, &settings, None, &SurfaceCache::default(), context)
    });
    let TaskEnd::Done(Ok(output)) = task.wait() else {
        panic!("the step was neither cancelled nor broken");
    };

    let supports = output
        .bodies
        .supports
        .expect("the step describes its supports");
    let [rule] = &supports.set.rules[..] else {
        panic!("one result for the one rule");
    };
    let [unreached] = &rule.unreached[..] else {
        panic!("the pin alone is out of reach: {:?}", rule.unreached);
    };
    assert!(unreached.spot.at.distance(point.as_dvec3()) < 0.1);
    assert_eq!(output.warnings.len(), 1);
    // A frozen step finds its description by the support body, which is there without supports.
    let support = &output.bodies.bodies[1];
    assert_eq!(support.role, BodyRole::Support);
    assert_eq!(support.placement, supports.placement);
}

#[test]
fn the_step_counts_fins_and_supports() {
    // A ledge on a post that stands in from one end, so that a corner is left to a support.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 15.0], [40.0, 20.0, 17.0], false);
    add_box(&mut mesh, [36.0, 0.0, 0.0], [38.0, 5.0, 15.5], false);
    let mut types = one_item("types", "type");
    let Value::Items(items) = &mut types else {
        unreachable!();
    };
    items[0]
        .values
        .insert(name("name"), Value::Text("Medium".to_owned()));
    items[0].values.insert(name("tines"), Value::Bool(false));
    let mut rules = one_item("rules", "overhangs");
    let Value::Items(items) = &mut rules else {
        unreachable!();
    };
    items[0]
        .values
        .insert(name("shape"), Value::Choice("fin".to_owned()));
    let given = ParamValues::from([(name("rules"), rules), (name("types"), types)]);
    let settings = SCHEMA.params.resolve(&given).expect("the settings fit");
    let skin = Skin {
        settings: SkinSettings {
            pattern: Pattern::Perlin,
            depth_mm: 0.2,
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
        half_width_mm: 20.0,
        faces: FaceSet::default(),
        paint: None,
        calm: Vec::new(),
    };
    let input = Bodies {
        bodies: vec![Body {
            mesh: Arc::new(mesh),
            placement: DAffine3::IDENTITY,
            role: BodyRole::Part,
            skin: Some(Arc::new(skin)),
        }],
        spare: Vec::new(),
        supports: None,
        frame: DAffine3::IDENTITY,
    };
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "supports", move |context| {
        support(&input, &settings, None, &SurfaceCache::default(), context)
    });
    let TaskEnd::Done(Ok(output)) = task.wait() else {
        panic!("the step was neither cancelled nor broken");
    };

    let set = output
        .bodies
        .supports
        .expect("the step describes its supports");
    let set = set.set;
    assert!(set.fins.len() > 1 && !set.tips.is_empty());
    let what = if set.tips.len() == 1 {
        "support"
    } else {
        "supports"
    };
    let counted = format!("{} fins, {} {what}, ", set.fins.len(), set.tips.len());
    assert!(output.facts.starts_with(&counted), "{}", output.facts);
    let calm = &output.bodies.bodies[0]
        .skin
        .as_ref()
        .expect("the part keeps its skin")
        .calm;
    // The skin is in imported coordinates, under the model by its lift.
    let lift = Vec3::Z * set.base.lift_mm;
    for at in set.fins.iter().flat_map(fins::contacts) {
        let smooth = calm
            .iter()
            .any(|calm| calm.at.distance(at - lift) < 1e-3 && calm.radius_mm > 0.37);
        assert!(smooth, "the skin is rough along the edge at {at}");
    }
}
