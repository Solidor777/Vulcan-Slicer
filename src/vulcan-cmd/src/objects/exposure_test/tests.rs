// SPDX-License-Identifier: AGPL-3.0-only
use std::collections::BTreeMap;

use glam::Vec3;
use vulcan_geom::Box3;
use vulcan_graph::scene::{PLATE, SLICE};
use vulcan_graph::{KindId, ObjectId, ParamName, Unit, Value, built_in_name as name};
use vulcan_profile::{Kind, Profile};

use super::tag::tag_mesh;
use crate::CommandError;
use crate::fixtures::Scene;

fn seconds(value: f64) -> Value {
    Value::Number {
        value,
        unit: Unit::Second,
    }
}

fn only(scene: &Scene, kind: &str) -> ObjectId {
    let kind = KindId::parse(kind).unwrap();
    let document = scene.engine.session().editor().document();
    document.objects_of_kind(&kind).next().unwrap().id()
}

fn value(scene: &Scene, id: ObjectId, setting: &str) -> Value {
    let document = scene.engine.session().editor().document();
    let object = document.object(id).unwrap();
    object.value(&name(setting)).unwrap().clone()
}

/// A scene with one 10 mm box and a complete resin on the plate.
fn scene(test: &str) -> Scene {
    let mut scene = Scene::new(test, &[Vec3::splat(10.0)]);
    let mut resin = Profile::new(Kind::Resin, "My grey");
    let mut needed = vec![
        ("layer_height".to_owned(), 0.05),
        ("exposure".to_owned(), 2.0),
        ("bottom_exposure".to_owned(), 30.0),
    ];
    for prefix in ["bottom", "normal"] {
        needed.push((format!("{prefix}_lift_1"), 5.0));
        needed.push((format!("{prefix}_lift_1_speed"), 1.0));
        needed.push((format!("{prefix}_return_1_speed"), 1.0));
    }
    for (setting, number) in needed {
        let setting = ParamName::new(&setting).unwrap();
        let Value::Number { unit, .. } = resin.values[&setting] else {
            panic!("{} is not a number", setting.as_str());
        };
        let value = Value::Number {
            value: number,
            unit,
        };
        resin.set(&setting, value).unwrap();
    }
    let bottom = ParamName::new("bottom_layers").unwrap();
    resin.set(&bottom, Value::Int(6)).unwrap();
    let plate = only(&scene, PLATE);
    scene.run(
        "object.set",
        &[
            ("objects", Value::RefList(vec![plate])),
            ("name", Value::Text("resin".to_owned())),
            ("value", Value::Text(resin.to_text())),
        ],
    );
    let step = only(&scene, SLICE);
    for (setting, value) in &resin.values {
        scene.run(
            "step.set",
            &[
                ("step", Value::Ref(Some(step))),
                ("name", Value::Text(setting.as_str().to_owned())),
                ("value", value.clone()),
            ],
        );
    }
    scene
}

/// Makes the printer of the plate one that reads .ctb files.
fn reads_ctb(scene: &mut Scene) {
    let plate = only(scene, PLATE);
    let Value::Text(text) = value(scene, plate, "machine") else {
        panic!("the plate has no machine");
    };
    let mut machine = Profile::from_text(&text).unwrap();
    for (setting, value) in [
        ("file_type", Value::Choice("ctb".to_owned())),
        ("file_ending", Value::Text("ctb".to_owned())),
    ] {
        machine
            .set(&ParamName::new(setting).unwrap(), value)
            .unwrap();
    }
    scene.run(
        "object.set",
        &[
            ("objects", Value::RefList(vec![plate])),
            ("name", Value::Text("machine".to_owned())),
            ("value", Value::Text(machine.to_text())),
        ],
    );
}

fn test_of(model: ObjectId, first: f64, count: i64) -> [(&'static str, Value); 4] {
    [
        ("object", Value::Ref(Some(model))),
        ("first", seconds(first)),
        ("step", seconds(0.5)),
        ("count", Value::Int(count)),
    ]
}

fn box_of(scene: &Scene, model: ObjectId) -> Box3 {
    scene.engine.world_box(model).unwrap()
}

#[test]
fn an_exposure_test_gives_each_copy_its_time_and_tag() {
    let mut scene = scene("exposure-test");
    reads_ctb(&mut scene);
    let model = scene.models[0];
    let before = box_of(&scene, model);

    scene.run("plate.exposure_test", &test_of(model, 1.5, 4));

    let said = scene.engine.jobs().iter().flat_map(|job| &job.said).last();
    let said = scene.engine.session().registry().text(said.unwrap());
    println!("{said}");
    assert!(said.starts_with("4 copies from 1.5 s to 3 s. The print takes about "));
    let mut tags = BTreeMap::new();
    let mut copies = Vec::new();
    for id in scene.all() {
        match value(&scene, id, "parent") {
            Value::Ref(Some(copy)) => {
                tags.insert(copy, id);
            }
            _ => copies.push(id),
        }
    }
    assert_eq!((copies.len(), tags.len()), (4, 4));
    // Reading order: rows from the back, each from left to right.
    copies.sort_by(|&a, &b| {
        let (a, b) = (box_of(&scene, a).min, box_of(&scene, b).min);
        b.y.round()
            .total_cmp(&a.y.round())
            .then(a.x.total_cmp(&b.x))
    });
    for (&copy, (time, title)) in copies.iter().zip([
        (1.5, "Tag 1.5 s"),
        (2.0, "Tag 2 s"),
        (2.5, "Tag 2.5 s"),
        (3.0, "Tag 3 s"),
    ]) {
        let tag = tags[&copy];
        assert_eq!(value(&scene, copy, "exposure"), seconds(time));
        assert_eq!(value(&scene, tag, "exposure"), seconds(time));
        assert_eq!(value(&scene, tag, "name"), Value::Text(title.to_owned()));
        let (copy, tag) = (box_of(&scene, copy), box_of(&scene, tag));
        assert!(
            (copy.min.y - tag.max.y - 2.0).abs() < 1e-4,
            "{copy:?} {tag:?}"
        );
        assert!(((copy.min.x + copy.max.x) - (tag.min.x + tag.max.x)).abs() < 1e-4);
        // Six bottom layers of 0.05 mm.
        assert!(
            tag.min.z.abs() < 1e-6 && (tag.max.z - 0.3).abs() < 1e-6,
            "{tag:?}"
        );
        println!("{title}: copy at {:?}, tag {:?}", copy.min, tag.size());
    }

    scene.run("edit.undo", &[]);

    assert_eq!(scene.all(), [model]);
    assert_eq!(value(&scene, model, "exposure"), seconds(0.0));
    assert_eq!(box_of(&scene, model), before);
}

#[test]
fn a_tag_is_closed_and_as_high_as_the_bottom_layers() {
    let mesh = tag_mesh("2.5", 0.3);

    let mut edges: BTreeMap<[u32; 2], [u32; 2]> = BTreeMap::new();
    for face in &mesh.faces {
        for at in 0..3 {
            let (from, to) = (face[at], face[(at + 1) % 3]);
            let seen = edges.entry([from.min(to), from.max(to)]).or_default();
            seen[usize::from(from > to)] += 1;
        }
    }
    assert!(edges.values().all(|&seen| seen == [1, 1]));
    let bounds = mesh.bounds().unwrap();
    assert!((bounds.min.z, (bounds.max.z - 0.3).abs() < 1e-6) == (0.0, true));
    // 3 cells of rim, digits of 9 and a point of 2, 2 between signs, and digits 18 high.
    assert!((bounds.max.x - 30.0 * 0.4).abs() < 1e-5);
    assert!((bounds.max.y - 24.0 * 0.4).abs() < 1e-5);
}

#[test]
fn a_printer_with_two_times_refuses_three_copies() {
    let mut scene = scene("exposure-two-times");
    let model = scene.models[0];

    let refused = scene.start("plate.exposure_test", &test_of(model, 2.0, 3));

    let Err(CommandError::Failed(why)) = refused else {
        panic!("three times were not refused: {refused:?}");
    };
    let why = scene.engine.session().registry().text(&why);
    println!("{why}");
    assert_eq!(
        why,
        "This printer can use 2 times in a layer. Supports and other models count too."
    );
    assert_eq!(scene.all(), [model]);
}
