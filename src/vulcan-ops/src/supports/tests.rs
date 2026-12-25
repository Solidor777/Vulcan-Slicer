// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the Supports step.

use glam::Vec3;
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

/// Adds a box; with `hollow` its faces look inwards, which cuts it out of a box round it.
fn add_box(mesh: &mut Mesh, [x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3], hollow: bool) {
    let base = mesh.vertices.len() as u32;
    for z in [z0, z1] {
        mesh.vertices
            .extend([[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| Vec3::new(x, y, z)));
    }
    let faces = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    mesh.faces.extend(faces.map(|[a, b, c]| {
        let [b, c] = if hollow { [c, b] } else { [b, c] };
        [base + a, base + b, base + c]
    }));
}

/// Adds a pin that hangs to a point at `point` from a square `half_mm` to each side, `rise_mm`
/// above it.
fn add_pin(mesh: &mut Mesh, point: Vec3, half_mm: f32, rise_mm: f32) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(point);
    mesh.vertices.extend(
        [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
            .map(|[x, y]| point + Vec3::new(x * half_mm, y * half_mm, rise_mm)),
    );
    let faces = [
        [0, 2, 1],
        [0, 3, 2],
        [0, 4, 3],
        [0, 1, 4],
        [1, 2, 3],
        [1, 3, 4],
    ];
    mesh.faces
        .extend(faces.map(|face| face.map(|corner| base + corner)));
}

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
        }],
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
