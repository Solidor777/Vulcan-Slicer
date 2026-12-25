// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the Edit supports step.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec2, Vec3};
use vulcan_graph::{BodyRole, ParamName};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::supports::{SupportsStep, support};

/// Adds a box from `low` to `high`.
fn add_box(mesh: &mut Mesh, low: Vec3, high: Vec3) {
    let base = mesh.vertices.len() as u32;
    for z in [low.z, high.z] {
        mesh.vertices.extend(
            [
                [low.x, low.y],
                [high.x, low.y],
                [high.x, high.y],
                [low.x, high.y],
            ]
            .map(|[x, y]| Vec3::new(x, y, z)),
        );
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
    mesh.faces
        .extend(faces.map(|face| face.map(|corner| base + corner)));
}

/// Adds a slab from 10 to 12 mm above the plate, 10 mm to each side of the middle.
fn add_slab(mesh: &mut Mesh) {
    add_box(
        mesh,
        Vec3::new(-10.0, -10.0, 10.0),
        Vec3::new(10.0, 10.0, 12.0),
    );
}

/// Adds a pin that hangs from inside the slab to a point 4 mm above the plate.
fn add_pin(mesh: &mut Mesh) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(Vec3::new(0.0, 0.0, 4.0));
    mesh.vertices.extend(
        [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[x, y]| Vec3::new(x, y, 10.5)),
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

fn slab(pin: bool) -> Arc<Mesh> {
    let mut mesh = Mesh::default();
    add_slab(&mut mesh);
    if pin {
        add_pin(&mut mesh);
    }
    Arc::new(mesh)
}

/// The model of `mesh` where `placed` puts it.
fn model(mesh: Arc<Mesh>, placed: DAffine3) -> Bodies {
    Bodies {
        bodies: vec![Body {
            mesh,
            placement: placed,
            role: BodyRole::Part,
            skin: None,
        }],
        spare: Vec::new(),
        supports: None,
        frame: placed,
    }
}

/// A new item of the list setting `setting` of `step`, numbered `number`.
fn item(
    step: &dyn StepType,
    setting: &str,
    kind: &str,
    number: u32,
    given: Vec<(&str, Value)>,
) -> Item {
    let def = step.schema().params.get(&name(setting));
    let given: ParamValues = given
        .into_iter()
        .map(|(setting, value)| (name(setting), value))
        .collect();
    let mut item = def
        .expect("the step has the setting")
        .ty
        .new_item(&ParamName::new(kind).unwrap(), &given, &[])
        .expect("the values fit");
    item.number = number;
    item
}

fn settings(step: &dyn StepType, lists: Vec<(&str, Vec<Item>)>) -> ParamValues {
    let given = lists
        .into_iter()
        .map(|(setting, items)| (name(setting), Value::Items(items)))
        .collect();
    step.schema()
        .params
        .resolve(&given)
        .expect("the settings fit")
}

/// The settings of a Supports step with one rule of `kind`.
fn one_rule(kind: &str, spacing_mm: f64) -> ParamValues {
    let rule = item(
        &SupportsStep,
        "rules",
        kind,
        1,
        vec![("spacing", Value::mm(spacing_mm))],
    );
    let medium = item(
        &SupportsStep,
        "types",
        "type",
        1,
        vec![("name", Value::Text("Medium".to_owned()))],
    );
    settings(
        &SupportsStep,
        vec![("rules", vec![rule]), ("types", vec![medium])],
    )
}

fn spot_value(spot: Spot) -> Value {
    Value::Spot {
        at: spot.at,
        facing: spot.facing,
        origin: spot.origin,
    }
}

fn under(x: f64, y: f64) -> Spot {
    Spot {
        at: DVec3::new(x, y, 10.0),
        facing: DVec3::NEG_Z,
        origin: 0,
    }
}

/// Runs `work` on a worker and answers what it gave.
fn on_worker<R: Send + 'static>(work: impl FnOnce(&TaskContext) -> R + Send + 'static) -> R {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    match pool.submit(Queue::Background, "test", work).wait() {
        TaskEnd::Done(done) => done,
        _ => panic!("the work did not finish"),
    }
}

/// The result of the Supports step on `input`.
fn supported(input: &Bodies, settings: &ParamValues, task: &TaskContext) -> Bodies {
    support(input, settings, None, &SurfaceCache::default(), task)
        .expect("the step works")
        .bodies
}

/// The result of the Edit supports step with `edits` on `input`.
fn after(input: &Bodies, edits: &[Item], task: &TaskContext) -> Bodies {
    let settings = settings(&EditSupportsStep, vec![("edits", edits.to_vec())]);
    edited(input, &settings, &SurfaceCache::default(), task)
        .expect("the step works")
        .bodies
}

fn set_of(bodies: &Bodies) -> &SupportSet {
    &bodies
        .supports
        .as_ref()
        .expect("the model has supports")
        .set
}

fn edit_of(kind: &str, number: u32, given: Vec<(&str, Value)>) -> Item {
    item(&EditSupportsStep, "edits", kind, number, given)
}

fn add_at(number: u32, spot: Spot) -> Item {
    edit_of("add", number, vec![("spot", spot_value(spot))])
}

/// The state of each edit of `bodies`.
fn states(bodies: &Bodies) -> Vec<EditState> {
    set_of(bodies).edits.iter().map(|edit| edit.state).collect()
}

/// Whether a support of `bodies` touches within 0.01 mm of `at`, in the coordinates of the
/// description.
fn touches(bodies: &Bodies, at: DVec3) -> bool {
    set_of(bodies)
        .trees
        .iter()
        .flat_map(|tree| tree.contacts())
        .any(|contact| contact.as_dvec3().distance(at) < 0.01)
}

#[test]
fn hand_edits_stay_when_an_earlier_step_changes() {
    on_worker(|task| {
        let (from, to) = (under(-5.0, -5.0), under(-6.0, -5.0));
        let edits = [
            add_at(1, under(5.0, 5.0)),
            add_at(2, from),
            edit_of(
                "move_tip",
                3,
                vec![("spot", spot_value(from)), ("to", spot_value(to))],
            ),
        ];
        let flat = model(slab(false), DAffine3::IDENTITY);
        let first = supported(&flat, &one_rule("islands", 4.0), task);
        assert_eq!(states(&after(&first, &edits, task)), [EditState::Held; 3]);

        let tilt = DAffine3::from_rotation_x(0.05);
        let lift = DAffine3::from_translation(DVec3::Z * 5.0);
        let again = supported(&model(slab(false), tilt), &one_rule("islands", 5.0), task);
        assert_ne!(set_of(&again).tips.len(), set_of(&first).tips.len());
        let edited = after(&again, &edits, task);
        assert_eq!(states(&edited), [EditState::Held; 3]);
        assert!(touches(&edited, (lift * tilt).transform_point3(to.at)));
        assert!(!touches(&edited, (lift * tilt).transform_point3(from.at)));

        // The same supports taken to where a turned and moved model stands.
        let turned =
            DAffine3::from_translation(DVec3::new(7.0, -3.0, 0.0)) * DAffine3::from_rotation_z(0.7);
        let mut there = again;
        for body in &mut there.bodies {
            body.placement = turned * body.placement;
        }
        there.frame = turned * there.frame;
        there.supports.as_mut().expect("supported").placement = turned;
        let edited = after(&there, &edits, task);
        assert_eq!(states(&edited), [EditState::Held; 3]);
        // The rules' supports came along with the model too.
        for tip in &set_of(&edited).tips {
            let at = (turned * lift * tilt).transform_point3(tip.spot.at);
            assert!(touches(&edited, at), "no support at {at}");
        }
        assert!(touches(
            &edited,
            (turned * lift * tilt).transform_point3(to.at)
        ));
    });
}

#[test]
fn an_edit_whose_spot_is_gone_is_listed_as_lost() {
    on_worker(|task| {
        // On the side of the pin, half way up.
        let on_pin = Spot {
            at: DVec3::new(0.0, -0.5, 7.25),
            facing: DVec3::new(0.0, -6.5, -1.0).normalize(),
            origin: 0,
        };
        let edits = [
            add_at(1, under(5.0, 5.0)),
            add_at(2, on_pin),
            add_at(3, under(-5.0, -5.0)),
        ];
        let rules = one_rule("lowest", 4.0);
        let with_pin = supported(&model(slab(true), DAffine3::IDENTITY), &rules, task);
        assert_eq!(
            states(&after(&with_pin, &edits, task)),
            [EditState::Held; 3]
        );

        let without = supported(&model(slab(false), DAffine3::IDENTITY), &rules, task);
        let lost = EditState::Lost {
            lost: 1,
            of: 1,
            why: LostWhy::NoSurface,
        };
        let edited = after(&without, &edits, task);
        assert_eq!(states(&edited), [EditState::Held, lost, EditState::Held]);
    });
}

#[test]
fn an_edit_of_a_rules_support_follows_it_after_a_tilt() {
    on_worker(|task| {
        let mut rules = one_rule("islands", 4.0);
        let both = ["islands", "overhangs"].map(|kind| {
            let spacing = vec![("spacing", Value::mm(4.0))];
            let number = if kind == "islands" { 1 } else { 2 };
            item(&SupportsStep, "rules", kind, number, spacing)
        });
        rules.insert(name("rules"), Value::Items(both.to_vec()));
        let flat = supported(&model(slab(false), DAffine3::IDENTITY), &rules, task);
        // Two supports away from the edges.
        let near = |x: f64, y: f64| {
            let there = under(x, y).at;
            let tips = set_of(&flat).tips.iter().map(|tip| tip.spot);
            tips.min_by(|a, b| a.at.distance(there).total_cmp(&b.at.distance(there)))
                .expect("the rules made supports")
        };
        let (gone, from) = (near(-4.0, -4.0), near(4.0, 4.0));
        let to = Spot {
            at: from.at + DVec3::X * 0.5,
            ..from
        };
        let edits = [
            edit_of(
                "remove",
                1,
                vec![("spots", Value::List(vec![spot_value(gone)]))],
            ),
            edit_of(
                "move_tip",
                2,
                vec![("spot", spot_value(from)), ("to", spot_value(to))],
            ),
        ];
        assert_eq!(states(&after(&flat, &edits, task)), [EditState::Held; 2]);

        let tilt = DAffine3::from_rotation_x(0.05) * DAffine3::from_rotation_y(0.07);
        let again = supported(&model(slab(false), tilt), &rules, task);
        let edited = after(&again, &edits, task);

        let states = states(&edited);
        assert!(
            matches!(
                states[..],
                [EditState::Moved { .. }, EditState::Moved { .. }]
            ),
            "{states:?}"
        );
        assert_eq!(set_of(&edited).tips.len(), set_of(&again).tips.len() - 1);
        let lift = DAffine3::from_translation(DVec3::Z * 5.0);
        assert!(touches(&edited, (lift * tilt).transform_point3(to.at)));
    });
}

#[test]
fn an_edit_never_lands_on_another_support() {
    on_worker(|task| {
        // Ten times as large, a distance in the model's units is ten times as long on the plate.
        let scaled = DAffine3::from_scale(DVec3::splat(10.0));
        let large = supported(
            &model(slab(false), scaled),
            &one_rule("islands", 40.0),
            task,
        );
        // Between the supports the rules made, so that some stand near enough to be followed to.
        let here = under(0.3, 0.3);
        let beside = |x: f64| Spot {
            at: here.at + DVec3::X * x,
            ..here
        };
        let remove_at = |spot: Spot| {
            let spots = Value::List(vec![spot_value(spot)]);
            edit_of("remove", 2, vec![("spots", spots)])
        };
        let lost = EditState::Lost {
            lost: 1,
            of: 1,
            why: LostWhy::NoSupport,
        };
        let mut add = add_at(1, here);

        let moved = states(&after(
            &large,
            &[add.clone(), remove_at(beside(0.03))],
            task,
        ));
        assert!(
            matches!(moved[1], EditState::Moved { by_mm } if (by_mm - 0.3).abs() < 1e-3),
            "{moved:?}"
        );
        // Further off, the spot names no support made by hand: a rule's is taken and that one stays.
        let missed = after(&large, &[add.clone(), remove_at(beside(0.06))], task);
        assert!(
            matches!(states(&missed)[1], EditState::Moved { by_mm } if by_mm > 1.0),
            "{:?}",
            states(&missed)
        );
        assert!(touches(
            &missed,
            scaled.transform_point3(here.at) + DVec3::Z * 5.0
        ));

        // Nor is a rule's support that a hand moved there.
        let tips = set_of(&large).tips.iter().map(|tip| tip.spot);
        let from = tips
            .min_by(|a, b| a.at.distance(here.at).total_cmp(&b.at.distance(here.at)))
            .expect("the rules made supports");
        let settings = vec![("spot", spot_value(from)), ("to", spot_value(here))];
        let moving = edit_of("move_tip", 1, settings);
        let missed = after(&large, &[moving, remove_at(beside(0.06))], task);
        assert_eq!(states(&missed)[0], EditState::Held);
        assert!(touches(
            &missed,
            scaled.transform_point3(here.at) + DVec3::Z * 5.0
        ));

        // The added support is off; the edit of it does not go to a rule's.
        add.on = false;
        let edited = after(&large, &[add, remove_at(here)], task);
        assert_eq!(states(&edited), [lost]);
        assert_eq!(set_of(&edited).tips, set_of(&large).tips);
    });
}

#[test]
fn a_support_left_with_nothing_to_stand_on_is_told() {
    on_worker(|task| {
        // A plate 30 mm up over a shelf with one hole, too narrow for the thin support's clearance.
        let mut mesh = Mesh::default();
        add_box(
            &mut mesh,
            Vec3::new(-25.0, -20.0, 30.0),
            Vec3::new(25.0, 20.0, 32.0),
        );
        let hole = (Vec2::new(-8.1, -1.0), Vec2::new(-5.1, 2.0));
        for (low, high) in [
            (Vec2::new(-30.0, -25.0), Vec2::new(hole.0.x, 25.0)),
            (Vec2::new(hole.1.x, -25.0), Vec2::new(30.0, 25.0)),
            (Vec2::new(hole.0.x, -25.0), Vec2::new(hole.1.x, hole.0.y)),
            (Vec2::new(hole.0.x, hole.1.y), Vec2::new(hole.1.x, 25.0)),
        ] {
            add_box(&mut mesh, low.extend(3.0), high.extend(20.0));
        }
        let input = model(Arc::new(mesh), DAffine3::IDENTITY);
        let shared = vec![
            (name("lift"), Value::mm(0.0)),
            (name("raft"), Value::Choice("none".to_owned())),
            (name("on_model"), Value::Bool(false)),
        ];
        let mut supports = settings(&SupportsStep, vec![("rules", Vec::new())]);
        supports.extend(shared);
        let base = supported(&input, &supports, task);

        let type_of = |number: u32, called: &str, trunk_mm: f64, clearance_mm: f64| {
            let values = vec![
                ("name", Value::Text(called.to_owned())),
                ("trunk", Value::mm(trunk_mm)),
                ("distance", Value::mm(clearance_mm)),
            ];
            item(&EditSupportsStep, "types", "type", number, values)
        };
        let spot = |x: f64, y: f64| Spot {
            at: DVec3::new(x, y, 30.0),
            facing: DVec3::NEG_Z,
            origin: 0,
        };
        let add = |number: u32, (x, y): (f64, f64), called: &str| {
            let values = vec![
                ("spot", spot_value(spot(x, y))),
                ("type", Value::Text(called.to_owned())),
            ];
            edit_of("add", number, values)
        };
        let spots = Value::List(vec![spot_value(spot(-6.6, 0.5))]);
        let edits = vec![
            add(1, (-6.6, 0.5), "Heavy"),
            add(2, (-11.1, 0.0), "Light"),
            edit_of("remove", 3, vec![("spots", spots)]),
        ];
        let types = vec![type_of(1, "Heavy", 1.2, 0.6), type_of(2, "Light", 0.8, 1.2)];
        let settings = settings(&EditSupportsStep, vec![("edits", edits), ("types", types)]);
        let edited = edited(&base, &settings, &SurfaceCache::default(), task)
            .expect("the step works")
            .bodies;

        assert_eq!(set_of(&edited).tips, []);
        let [first, second, third] = states(&edited)[..] else {
            panic!("{:?}", states(&edited));
        };
        assert_eq!(first, EditState::Held);
        assert!(matches!(second, EditState::Lost { .. }), "{second:?}");
        assert_eq!(third, EditState::Held);
    });
}
