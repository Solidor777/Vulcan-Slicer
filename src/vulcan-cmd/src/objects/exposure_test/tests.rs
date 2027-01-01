// SPDX-License-Identifier: AGPL-3.0-only
use std::collections::BTreeMap;

use glam::{DVec3, Vec3};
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
    scene_of(test, &[Vec3::splat(10.0)])
}

/// A scene with a box of each of `sizes` and a complete resin on the plate.
fn scene_of(test: &str, sizes: &[Vec3]) -> Scene {
    let mut scene = Scene::new(test, sizes);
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
    set_machine(
        scene,
        &[
            ("file_type", Value::Choice("ctb".to_owned())),
            ("file_ending", Value::Text("ctb".to_owned())),
        ],
    );
}

/// Changes settings of the printer of the plate.
fn set_machine(scene: &mut Scene, settings: &[(&str, Value)]) {
    let plate = only(scene, PLATE);
    let Value::Text(text) = value(scene, plate, "machine") else {
        panic!("the plate has no machine");
    };
    let mut machine = Profile::from_text(&text).unwrap();
    for (setting, value) in settings {
        machine
            .set(&ParamName::new(setting).unwrap(), value.clone())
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

fn is_tag(scene: &Scene, model: ObjectId) -> bool {
    matches!(value(scene, model, "name"), Value::Text(title) if title.starts_with("Tag "))
}

/// The one tag that lies 2 mm in front of `copy`, middle to middle.
fn tag_before(scene: &Scene, copy: ObjectId) -> ObjectId {
    let copy = box_of(scene, copy);
    let mut before = scene.all().into_iter().filter(|&id| {
        let tag = box_of(scene, id);
        is_tag(scene, id)
            && (copy.min.y - tag.max.y - 2.0).abs() < 1e-4
            && ((copy.min.x + copy.max.x) - (tag.min.x + tag.max.x)).abs() < 1e-4
    });
    let tag = before.next().expect("a tag lies in front of the copy");
    assert_eq!(before.next(), None, "one tag to a copy");
    tag
}

/// The name of the group that `model` is in.
fn group_name(scene: &Scene, model: ObjectId) -> String {
    let Value::Ref(Some(group)) = value(scene, model, "parent") else {
        panic!("{model} is in no group");
    };
    match value(scene, group, "name") {
        Value::Text(title) => title,
        other => panic!("{other:?}"),
    }
}

/// What the run that ended last said.
fn said(scene: &Scene) -> String {
    let said = scene.engine.jobs().iter().flat_map(|job| &job.said).last();
    scene.engine.session().registry().text(said.unwrap())
}

#[test]
fn a_second_test_and_later_supports_leave_every_tag_on_the_plate() {
    let mut scene = scene("exposure-again");
    reads_ctb(&mut scene);
    let model = scene.models[0];
    scene.run("plate.exposure_test", &test_of(model, 1.5, 3));

    // A place on the model's own mesh, the middle of its underside.
    let spot = Value::Spot {
        at: DVec3::new(5.0, 5.0, 0.0),
        facing: -DVec3::Z,
        origin: 0,
    };
    scene.run(
        "support.place",
        &[("model", Value::Ref(Some(model))), ("spot", spot)],
    );
    assert!(box_of(&scene, model).size().z > 10.5 || box_of(&scene, model).min.z > 0.5);

    let first: Vec<ObjectId> = scene.all();
    scene.run("plate.exposure_test", &test_of(model, 2.0, 2));

    scene.run("plate.arrange", &[("turns", Value::Bool(false))]);

    for id in scene.all() {
        if is_tag(&scene, id) {
            let tag = box_of(&scene, id);
            assert!(tag.min.z.abs() < 1e-6, "{tag:?}");
        }
    }
    let mut copies: Vec<ObjectId> = scene.all();
    copies.retain(|&id| !is_tag(&scene, id));
    assert_eq!(copies.len(), 4);
    assert_eq!(copies.iter().filter(|id| !first.contains(id)).count(), 1);
    for copy in copies {
        assert!(group_name(&scene, copy).starts_with("Test "));
        let mut with_it = scene.all().into_iter().filter(|&id| {
            is_tag(&scene, id) && value(&scene, id, "parent") == value(&scene, copy, "parent")
        });
        let tag = with_it.next().expect("a tag is in the group of the copy");
        assert_eq!(with_it.next(), None, "one tag to a copy");
        assert_eq!(
            value(&scene, tag, "exposure"),
            value(&scene, copy, "exposure")
        );
        // Supports widen what a copy fills towards its tag.
        let (copy, tag) = (box_of(&scene, copy), box_of(&scene, tag));
        assert!(tag.max.y <= copy.min.y + 1e-4, "{copy:?} {tag:?}");
        assert!(((copy.min.x + copy.max.x) - (tag.min.x + tag.max.x)).abs() < 1e-4);
    }
    assert_eq!(
        scene.all().iter().filter(|&&id| is_tag(&scene, id)).count(),
        5
    );
}

#[test]
fn the_time_of_a_test_is_the_one_the_sliced_plate_takes() {
    let sizes = [10.0, 30.0, 80.0].map(|height| Vec3::new(10.0, 10.0, height));
    let mut scene = scene_of("exposure-time", &sizes);
    reads_ctb(&mut scene);
    let [model, _, beside] = scene.models[..] else {
        panic!("three boxes");
    };
    scene.run(
        "object.move",
        &[
            ("objects", Value::RefList(vec![beside])),
            ("by", Value::Point3(DVec3::new(-100.0, 0.0, 0.0))),
        ],
    );

    scene.run("plate.exposure_test", &test_of(model, 1.5, 4));
    let said = said(&scene);
    scene.run("slice.run", &[]);

    let plate = only(&scene, PLATE);
    let numbers = scene.engine.slice(plate).numbers.unwrap();
    let total = (numbers.time_s.unwrap() / 60.0).round() as u64;
    let (hours, minutes) = (total / 60, total % 60);
    assert!(hours > 0);
    assert!(
        said.ends_with(&format!("about {hours} h {minutes} min.")),
        "{said} against {hours} h {minutes} min"
    );
}

#[test]
fn a_printer_with_one_time_names_the_setting() {
    let mut scene = scene("exposure-one-time");
    set_machine(
        &mut scene,
        &[("times_in_layer", Value::Choice("one".to_owned()))],
    );
    let model = scene.models[0];

    let refused = scene.start("plate.exposure_test", &test_of(model, 2.0, 2));

    let Err(CommandError::Failed(why)) = refused else {
        panic!("two times were not refused: {refused:?}");
    };
    assert_eq!(
        scene.engine.session().registry().text(&why),
        "This printer gives every part the same time. See Times per layer in the printer settings."
    );
}

#[test]
fn a_plate_with_room_for_one_copy_says_so() {
    let mut scene = scene_of("exposure-one-copy", &[Vec3::new(180.0, 120.0, 10.0)]);
    reads_ctb(&mut scene);
    let model = scene.models[0];

    scene.run("plate.exposure_test", &test_of(model, 2.0, 2));

    let failed = scene.engine.jobs().iter().last().unwrap();
    let crate::JobState::Failed(why) = &failed.state else {
        panic!("two copies fit: {:?}", failed.state);
    };
    assert_eq!(
        scene.engine.session().registry().text(why),
        "Only 1 copy fits on the plate."
    );
    assert_eq!(scene.all(), [model]);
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
    assert!(said.starts_with("4 copies from 1.5 s to 3 s. The print takes about "));
    let (tags, mut copies): (Vec<ObjectId>, Vec<ObjectId>) =
        scene.all().into_iter().partition(|&id| is_tag(&scene, id));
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
        let tag = tag_before(&scene, copy);
        assert_eq!(value(&scene, copy, "exposure"), seconds(time));
        assert_eq!(value(&scene, tag, "exposure"), seconds(time));
        assert_eq!(value(&scene, tag, "name"), Value::Text(title.to_owned()));
        assert_eq!(value(&scene, tag, "parent"), value(&scene, copy, "parent"));
        assert_eq!(group_name(&scene, copy), title.replace("Tag", "Test"));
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
    }

    scene.run("edit.undo", &[]);

    assert_eq!(scene.all(), [model]);
    assert_eq!(value(&scene, model, "exposure"), seconds(0.0));
    assert_eq!(box_of(&scene, model), before);
    assert_eq!(value(&scene, model, "parent"), Value::Ref(None));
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
    assert_eq!(
        why,
        "This printer can use 2 times in a layer. Supports and other models count too."
    );
    assert_eq!(scene.all(), [model]);
}

#[test]
fn tags_and_the_closing_words_say_the_times_the_file_gives() {
    let mut scene = scene("exposure-held");
    set_machine(
        &mut scene,
        &[
            ("file_type", Value::Choice("anycubic".to_owned())),
            ("file_version", Value::Choice("1".to_owned())),
            ("file_ending", Value::Text("pws".to_owned())),
            ("times_in_layer", Value::Choice("grey".to_owned())),
        ],
    );
    let model = scene.models[0];
    let mut wanted = test_of(model, 2.0, 3);
    wanted[2] = ("step", seconds(1.0));

    scene.run("plate.exposure_test", &wanted);

    assert!(
        said(&scene).starts_with("3 copies from 1.69 s to 4 s. "),
        "{}",
        said(&scene)
    );
    let mut titles: Vec<String> = scene
        .all()
        .into_iter()
        .filter(|&id| is_tag(&scene, id))
        .map(|id| match value(&scene, id, "name") {
            Value::Text(title) => title,
            other => panic!("{other:?}"),
        })
        .collect();
    titles.sort();
    assert_eq!(titles, ["Tag 1.69 s", "Tag 2.68 s", "Tag 4 s"]);
}

#[test]
fn a_test_with_times_of_one_grey_is_refused() {
    let mut scene = scene("exposure-one-grey");
    set_machine(
        &mut scene,
        &[
            ("file_type", Value::Choice("anycubic".to_owned())),
            ("file_version", Value::Choice("1".to_owned())),
            ("file_ending", Value::Text("pws".to_owned())),
            ("times_in_layer", Value::Choice("grey".to_owned())),
        ],
    );
    let model = scene.models[0];

    // The file has no grey between full white and the one for 2.9 s of 3.4 s.
    let refused = scene.start("plate.exposure_test", &test_of(model, 2.9, 2));

    let Err(CommandError::Failed(why)) = refused else {
        panic!("two times of one grey were not refused: {refused:?}");
    };
    assert_eq!(
        scene.engine.session().registry().text(&why),
        "This printer cannot tell 2.9 s from 3.4 s. Use a longer time step."
    );
    assert_eq!(scene.all(), [model]);
}

/// Attaches the second box of `scene` to the first, and returns both.
fn attached(scene: &mut Scene) -> [ObjectId; 2] {
    let [host, part] = scene.models[..] else {
        panic!("two boxes");
    };
    let place = |at: DVec3, facing: DVec3| Value::Spot {
        at,
        facing,
        origin: 0,
    };
    scene.run(
        "object.attach",
        &[
            ("model", Value::Ref(Some(part))),
            ("here", place(DVec3::new(2.5, 2.5, 0.0), DVec3::NEG_Z)),
            ("to", Value::Ref(Some(host))),
            ("there", place(DVec3::new(5.0, 5.0, 10.0), DVec3::Z)),
        ],
    );
    [host, part]
}

#[test]
fn an_exposure_test_gives_attached_parts_the_time_of_their_copy() {
    let sizes = [Vec3::splat(10.0), Vec3::splat(5.0)];
    let mut scene = scene_of("exposure-attached", &sizes);
    reads_ctb(&mut scene);
    let [host, _] = attached(&mut scene);

    scene.run("plate.exposure_test", &test_of(host, 1.5, 3));

    let models: Vec<ObjectId> = scene.all();
    let parts: Vec<ObjectId> = models
        .iter()
        .copied()
        .filter(|&id| !is_tag(&scene, id))
        .filter(|&id| box_of(&scene, id).size().x < 6.0)
        .collect();
    assert_eq!(parts.len(), 3);
    for part in parts {
        let Value::Ref(Some(copy)) = value(&scene, part, "parent") else {
            panic!("{part} is not attached");
        };
        assert_ne!(value(&scene, copy, "exposure"), seconds(0.0));
        assert_eq!(
            value(&scene, part, "exposure"),
            value(&scene, copy, "exposure")
        );
    }
}

#[test]
fn an_exposure_test_refuses_an_attached_model() {
    let sizes = [Vec3::splat(10.0), Vec3::splat(5.0)];
    let mut scene = scene_of("exposure-of-attached", &sizes);
    reads_ctb(&mut scene);
    let [host, part] = attached(&mut scene);

    scene.run("plate.exposure_test", &test_of(part, 1.5, 3));

    let failed = scene.engine.jobs().iter().last().unwrap();
    assert!(
        matches!(failed.state, crate::JobState::Failed(_)),
        "{:?}",
        failed.state
    );
    assert_eq!(scene.all(), [host, part]);
    assert_eq!(value(&scene, part, "parent"), Value::Ref(Some(host)));
}
