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
fn a_support_added_by_hand_takes_the_place_of_the_one_a_rule_puts_there() {
    on_worker(|task| {
        let rules = one_rule("islands", 4.0);
        let ruled = supported(&model(slab(false), DAffine3::IDENTITY), &rules, task);
        let spot = set_of(&ruled).tips[0].spot;
        let all = set_of(&ruled).tips.len();

        let edited = after(&ruled, &[add_at(1, spot)], task);

        let tips = &set_of(&edited).tips;
        let hand = tips
            .iter()
            .filter(|tip| matches!(tip.maker, Maker::Hand { .. }))
            .count();
        assert_eq!((hand, tips.len()), (1, all));
    });
}

/// `spot` moved 1.5 mm along X towards the middle: beside it, and within what a support holds.
fn beside(spot: Spot) -> Spot {
    Spot {
        at: spot.at - DVec3::X * 1.5 * spot.at.x.signum(),
        ..spot
    }
}

/// How many tips of `bodies` rules put.
fn ruled_tips(bodies: &Bodies) -> usize {
    let tips = set_of(bodies).tips.iter();
    tips.filter(|tip| matches!(tip.maker, Maker::Rule { .. }))
        .count()
}

#[test]
fn a_support_added_beside_the_support_of_an_island_leaves_it() {
    on_worker(|task| {
        let rules = one_rule("islands", 4.0);
        let ruled = supported(&model(slab(false), DAffine3::IDENTITY), &rules, task);
        let spot = set_of(&ruled).tips[0].spot;

        let edited = after(&ruled, &[add_at(1, beside(spot))], task);

        assert_eq!(states(&edited), [EditState::Held]);
        assert_eq!(ruled_tips(&edited), ruled_tips(&ruled));
    });
}

#[test]
fn a_rules_support_given_another_type_stays_beside_one_added_by_hand() {
    on_worker(|task| {
        // A slab on a post has an underside that is no island.
        let mut table = Mesh::default();
        add_slab(&mut table);
        add_box(
            &mut table,
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(1.0, 1.0, 10.5),
        );
        let table = model(Arc::new(table), DAffine3::IDENTITY);
        let ruled = supported(&table, &one_rule("overhangs", 4.0), task);
        let tips = &set_of(&ruled).tips;
        let far = tips
            .iter()
            .max_by(|a, b| a.spot.at.x.total_cmp(&b.spot.at.x))
            .expect("the rule supports the slab");
        let spot = far.spot;
        let add = add_at(2, beside(spot));
        let plain = after(&ruled, std::slice::from_ref(&add), task);
        assert!(ruled_tips(&plain) < ruled_tips(&ruled));

        let heavy = item(
            &EditSupportsStep,
            "types",
            "type",
            1,
            vec![("name", Value::Text("Heavy".to_owned()))],
        );
        let retype = edit_of(
            "set_type",
            1,
            vec![
                ("spots", Value::List(vec![spot_value(spot)])),
                ("type", Value::Text("Heavy".to_owned())),
            ],
        );
        let settings = settings(
            &EditSupportsStep,
            vec![("edits", vec![retype, add]), ("types", vec![heavy])],
        );
        let edited = edited(&ruled, &settings, &SurfaceCache::default(), task)
            .expect("the step works")
            .bodies;

        assert_eq!(states(&edited), [EditState::Held; 2]);
        let kept = set_of(&edited).tips.iter().any(|tip| tip.spot == spot);
        assert!(kept, "the retyped support is gone");
    });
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

/// The edit that draws a fin from `first` to `second`.
fn draw(number: u32, first: Spot, second: Spot) -> Item {
    let ends = vec![("first", spot_value(first)), ("second", spot_value(second))];
    edit_of("add_fin", number, ends)
}

/// The model of `mesh` where `placed` puts it, held up as for supports and with none yet.
fn bare(mesh: Arc<Mesh>, placed: DAffine3, task: &TaskContext) -> Bodies {
    let mut settings = one_rule("islands", 4.0);
    settings.insert(name("rules"), Value::Items(Vec::new()));
    supported(&model(mesh, placed), &settings, task)
}

#[test]
fn a_drawn_fin_is_held_moved_or_lost() {
    on_worker(|task| {
        let edits = [draw(1, under(-6.0, 0.0), under(6.0, 0.0))];
        // A slab whose underside is at `low` mm and which ends at `right` mm.
        let drawn_on = |low: f32, right: f32, placed: DAffine3| {
            let mut mesh = Mesh::default();
            add_box(
                &mut mesh,
                Vec3::new(-10.0, -10.0, low),
                Vec3::new(right, 10.0, 12.0),
            );
            after(&bare(Arc::new(mesh), placed, task), &edits, task)
        };
        let flat = DAffine3::IDENTITY;
        assert_eq!(states(&drawn_on(10.0, 10.0, flat)), [EditState::Held]);
        assert_eq!(states(&drawn_on(9.97, 10.0, flat)), [EditState::Held]);
        let higher = states(&drawn_on(10.3, 10.0, flat));
        assert!(
            matches!(higher[..], [EditState::Moved { by_mm }] if (by_mm - 0.3).abs() < 1e-3),
            "{higher:?}"
        );
        let cut = drawn_on(10.0, 2.0, flat);
        let lost = EditState::Lost {
            lost: 1,
            of: 2,
            why: LostWhy::NoSurface,
        };
        assert_eq!(states(&cut), [lost]);
        assert_eq!(set_of(&cut).fins, []);

        let tilt = DAffine3::from_rotation_x(5f64.to_radians());
        let tilted = drawn_on(10.0, 10.0, tilt);
        assert_eq!(states(&tilted), [EditState::Held]);
        let set = set_of(&tilted);
        let support = &tilted.bodies.last().expect("the supports").mesh;
        let line_y = tilt.transform_point3(under(0.0, 0.0).at).y as f32;
        let corners: Vec<Vec3> = support.faces[..set.fin_ends[0] as usize]
            .iter()
            .flatten()
            .map(|&corner| support.vertices[corner as usize])
            .collect();
        // Half the width of a Medium wall on every side of its line, from the raft to the edge.
        assert!(corners.iter().all(|at| (at.y - line_y).abs() < 0.55));
        assert!(corners.iter().any(|at| at.z < 1.0));
        assert!(corners.iter().any(|at| at.z > 14.0));
    });
}

#[test]
fn an_edit_of_a_rules_fin_follows_it() {
    on_worker(|task| {
        let ruled = |spacing_mm: f64| {
            let given = vec![
                ("spacing", Value::mm(spacing_mm)),
                ("shape", Value::Choice("fin".to_owned())),
            ];
            let rule = item(&SupportsStep, "rules", "islands", 1, given);
            let mut settings = one_rule("islands", spacing_mm);
            settings.insert(name("rules"), Value::Items(vec![rule]));
            supported(&model(slab(false), DAffine3::IDENTITY), &settings, task)
        };
        // The ends of each fin, as far across the slab as the model has them.
        let across = |bodies: &Bodies| -> Vec<f64> {
            let fins = &set_of(bodies).fins;
            fins.iter().map(|fin| fin.ends[0].at.y).collect()
        };
        let first = ruled(4.0);
        assert_eq!(across(&first), [-8.0, -4.0, 0.0, 4.0, 8.0]);
        let ends = set_of(&first).fins[3].ends.map(spot_value);
        let edits = [edit_of(
            "remove",
            1,
            vec![("fins", Value::List(ends.to_vec()))],
        )];
        let edited = after(&first, &edits, task);
        assert_eq!(states(&edited), [EditState::Held]);
        assert_eq!(across(&edited), [-8.0, -4.0, 0.0, 8.0]);

        let again = ruled(5.0);
        assert_eq!(across(&again), [-7.5, -2.5, 2.5, 7.5]);
        let edited = after(&again, &edits, task);
        let states = states(&edited);
        assert!(
            matches!(states[..], [EditState::Moved { .. }]),
            "{states:?}"
        );
        assert_eq!(across(&edited), [-7.5, -2.5, 7.5]);
    });
}

#[test]
fn a_trunk_added_beside_a_drawn_fin_keeps_clear() {
    on_worker(|task| {
        let flat = bare(slab(false), DAffine3::IDENTITY, task);
        let (from, to) = (under(-6.0, 0.0), under(6.0, 0.0));
        let drawn = [draw(1, from, to), add_at(2, under(0.0, 0.9))];
        // Near enough that the fin's old wall is in the way of one built beside it.
        let (far_from, far_to) = (under(-6.0, 1.0), under(6.0, 1.0));
        let onto = vec![
            ("first", spot_value(far_from)),
            ("second", spot_value(far_to)),
            ("to_first", spot_value(from)),
            ("to_second", spot_value(to)),
        ];
        let moved = [
            draw(1, far_from, far_to),
            edit_of("move_fin", 2, onto),
            add_at(3, under(0.0, 0.9)),
        ];
        for edits in [&drawn[..], &moved[..]] {
            let edited = after(&flat, edits, task);
            assert_eq!(states(&edited), vec![EditState::Held; edits.len()]);
            let [tree] = &set_of(&edited).trees[..] else {
                panic!("one support was added");
            };
            // Half a Medium wall, half its trunk and the room kept from the model, less what the
            // walls are looked at with.
            let root = tree.root().position;
            assert!(root.y.abs() > 1.6 - 0.025, "a trunk at {root}");
        }
    });
}

#[test]
fn what_is_tried_is_what_is_made() {
    on_worker(|task| {
        let flat = bare(slab(false), DAffine3::IDENTITY, task);
        let edit = draw(1, under(-6.0, 0.0), under(6.0, 0.0));
        let tried = try_edit(&flat, &edit, &[], &SurfaceCache::default(), task)
            .expect("not stopped")
            .expect("the fin stands");
        let made = after(&flat, &[edit], task);
        let support = &made.bodies.last().expect("the supports").mesh;
        let faces = set_of(&made).fin_ends[0] as usize;
        assert_eq!(tried.tree_mesh.faces, support.faces[..faces]);
        let vertices = tried.tree_mesh.vertices.len();
        assert_eq!(tried.tree_mesh.vertices, support.vertices[..vertices]);
    });
}

#[test]
fn a_drawn_fin_has_its_tines_as_far_apart_as_its_type_says() {
    on_worker(|task| {
        let mut mesh = Mesh::default();
        add_box(
            &mut mesh,
            Vec3::new(-20.0, -10.0, 10.0),
            Vec3::new(20.0, 10.0, 12.0),
        );
        let flat = bare(Arc::new(mesh), DAffine3::IDENTITY, task);
        let size = |number, name: &str, apart_mm: f64| {
            let given = vec![
                ("name", Value::Text(name.to_owned())),
                ("tine_distance", Value::mm(apart_mm)),
            ];
            item(&EditSupportsStep, "types", "type", number, given)
        };
        let types = vec![size(1, "Near", 4.0), size(2, "Far", 10.0)];
        // The distances between the tines next to each other of the one fin that `edits` make.
        let apart = |edits: Vec<Item>| {
            let lists = vec![("edits", edits), ("types", types.clone())];
            let settings = settings(&EditSupportsStep, lists);
            let made = edited(&flat, &settings, &SurfaceCache::default(), task)
                .expect("the step works")
                .bodies;
            let set = set_of(&made);
            assert_eq!(set.fins.len(), 1, "{:?}", set.edits);
            // What a tine holds of the surface round it does not grow with the distance.
            let group = &set.groups[usize::from(set.fins[0].group)];
            assert_eq!(group.spacing_mm, 4.0);
            set.fins[0]
                .pieces
                .iter()
                .flat_map(|piece| piece.tines.windows(2))
                .map(|pair| pair[0].distance(pair[1]))
                .collect::<Vec<_>>()
        };
        let ends = [under(-16.0, 0.0), under(16.0, 0.0)];
        let drawn = |kind: &str| {
            let [first, second] = ends.map(spot_value);
            let given = vec![
                ("first", first),
                ("second", second),
                ("type", Value::Text(kind.to_owned())),
            ];
            edit_of("add_fin", 1, given)
        };
        let far = |gaps: &[f32]| gaps.iter().all(|&gap| gap > 5.0 && gap <= 10.0);

        let near = apart(vec![drawn("Near")]);
        assert!(near.iter().all(|&gap| gap <= 4.0), "{near:?}");
        let made_far = apart(vec![drawn("Far")]);
        assert!(!made_far.is_empty() && far(&made_far), "{made_far:?}");

        let named = Value::List(ends.map(spot_value).to_vec());
        let given = vec![("fins", named), ("type", Value::Text("Far".to_owned()))];
        let set_type = apart(vec![drawn("Near"), edit_of("set_type", 2, given)]);
        assert!(!set_type.is_empty() && far(&set_type), "{set_type:?}");
    });
}

#[test]
fn a_type_that_opens_a_stretch_of_a_fin_says_how_long_it_is() {
    on_worker(|task| {
        let mut mesh = Mesh::default();
        add_box(
            &mut mesh,
            Vec3::new(-20.0, -10.0, 10.0),
            Vec3::new(20.0, 10.0, 12.0),
        );
        // A leg beside the middle of the fin, with room for a Medium wall and not for a wider one.
        add_box(
            &mut mesh,
            Vec3::new(-2.0, 1.4, 0.0),
            Vec3::new(2.0, 4.0, 10.0),
        );
        let model = bare(Arc::new(mesh), DAffine3::IDENTITY, task);
        let given = vec![
            ("name", Value::Text("Wide".to_owned())),
            ("trunk", Value::mm(2.4)),
        ];
        let wide = item(&EditSupportsStep, "types", "type", 1, given);
        let ends = [under(-16.0, 0.0), under(16.0, 0.0)].map(spot_value);
        let given = vec![
            ("fins", Value::List(ends.to_vec())),
            ("type", Value::Text("Wide".to_owned())),
        ];
        let edits = vec![
            draw(1, under(-16.0, 0.0), under(16.0, 0.0)),
            edit_of("set_type", 2, given),
        ];
        let lists = vec![("edits", edits), ("types", vec![wide])];
        let settings = settings(&EditSupportsStep, lists);
        let made = edited(&model, &settings, &SurfaceCache::default(), task)
            .expect("the step works")
            .bodies;
        let set = set_of(&made);
        let missing: Vec<f32> = set.edits.iter().map(|edit| edit.missing_mm).collect();
        assert_eq!(missing[0], 0.0, "{:?}", set.edits);
        assert!(missing[1] > 4.0 && missing[1] < 12.0, "{:?}", set.edits);
    });
}
