// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the Edit supports step.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_graph::{BodyRole, ParamName};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::supports::{SupportsStep, support};

/// Adds a slab from 10 to 12 mm above the plate, 10 mm to each side of the middle.
fn add_slab(mesh: &mut Mesh) {
    let base = mesh.vertices.len() as u32;
    for z in [10.0, 12.0] {
        mesh.vertices.extend(
            [[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]]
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
        }],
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
    }
}

fn under(x: f64, y: f64) -> Spot {
    Spot {
        at: DVec3::new(x, y, 10.0),
        facing: DVec3::NEG_Z,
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
fn an_edit_never_lands_on_another_support() {
    on_worker(|task| {
        let flat = model(slab(false), DAffine3::IDENTITY);
        let base = supported(&flat, &one_rule("islands", 4.0), task);
        let tip = set_of(&base).tips[0].spot;
        let beside = Spot {
            at: tip.at + DVec3::X * 0.6,
            ..tip
        };
        let spots = Value::List(vec![spot_value(beside)]);
        let edited = after(&base, &[edit_of("remove", 1, vec![("spots", spots)])], task);

        let lost = EditState::Lost {
            lost: 1,
            of: 1,
            why: LostWhy::NoSupport,
        };
        assert_eq!(states(&edited), [lost]);
        let mut set = set_of(&edited).clone();
        set.edits.clear();
        assert_eq!(&set, set_of(&after(&base, &[], task)));
    });
}
