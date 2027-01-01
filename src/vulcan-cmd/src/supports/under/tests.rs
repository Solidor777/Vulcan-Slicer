// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::{BodyRole, KindId, ObjectId, ParamValues, Value, built_in_name as name, scene};
use vulcan_io::write_stl;

use crate::checks::CheckState;
use crate::fixtures::{Scene, cmd, link};
use crate::issues::tests::save_resin;
use crate::supports::tests::Bench;
use crate::{FixAct, IssueKind, IssueSize};

#[test]
fn supports_under_two_spots_are_one_undo() {
    let mut scene = Scene::new("support-under", &[Vec3::splat(20.0)]);
    let cube = scene.models[0];
    let entries = |scene: &Scene| scene.engine.session().editor().history().undo_len();
    let tips = |scene: &Scene| {
        let bodies = scene.engine.evaluator().bodies(cube, None).unwrap();
        bodies
            .supports
            .as_ref()
            .map_or(0, |supports| supports.set.tips.len())
    };
    // A model that floats has an underside to hold.
    let raise = [
        ("objects", Value::RefList(vec![cube])),
        ("by", Value::Point3(DVec3::Z * 5.0)),
    ];
    scene.run("object.move", &raise);
    let before = entries(&scene);
    let bounds = scene.engine.world_box(cube).unwrap();
    let places = [-5.0, 5.0].map(|aside| {
        let at = bounds.centre().with_z(bounds.min.z) + DVec3::X * aside;
        Value::Point3(at)
    });
    let params = [("model", link(cube)), ("at", Value::List(places.to_vec()))];
    scene.run("support.place_under", &params);
    assert_eq!((entries(&scene), tips(&scene)), (before + 1, 2));

    scene.run("edit.undo", &[]);
    assert_eq!(tips(&scene), 0);
}

#[test]
fn a_support_is_put_under_a_sharp_tip() {
    let test = "support-tip";
    let folder = std::env::temp_dir().join(format!("vulcan-scene-{test}-{}", std::process::id()));
    save_resin(&folder.join("data"));
    let mut scene = Scene::new(test, &[]);
    // A spike of 4 by 4 mm and 8 mm high that stands on its point, at the origin of the file.
    let corners = vec![
        Vec3::ZERO,
        Vec3::new(-2.0, -2.0, 8.0),
        Vec3::new(2.0, -2.0, 8.0),
        Vec3::new(2.0, 2.0, 8.0),
        Vec3::new(-2.0, 2.0, 8.0),
    ];
    let faces = vec![
        [0, 2, 1],
        [0, 3, 2],
        [0, 4, 3],
        [0, 1, 4],
        [1, 2, 3],
        [1, 3, 4],
    ];
    let path = folder.join("spike.stl");
    let parts = [(Mesh::new(corners, faces).into(), DAffine3::IDENTITY)];
    write_stl(&path, &parts, &mut |_| true).unwrap();
    let paths = Value::List(vec![Value::Path(path)]);
    scene.run("file.import", &[("paths", paths)]);
    let spike = scene.all()[0];
    let raise = [
        ("objects", Value::RefList(vec![spike])),
        ("by", Value::Point3(DVec3::Z * 5.0)),
    ];
    scene.run("object.move", &raise);
    let document = scene.engine.session().editor().document();
    let plate = document
        .objects_of_kind(&vulcan_graph::KindId::parse(scene::PLATE).unwrap())
        .next()
        .unwrap()
        .id();
    let resin = ("name", Value::Text("Grey".to_owned()));
    scene.run("plate.set_resin", &[("plate", link(plate)), resin]);
    scene.pump_until(|engine| {
        engine.is_settled() && engine.issues(plate).state == CheckState::Ready
    });

    let list = scene.engine.issues(plate);
    let island = list
        .issues
        .iter()
        .find(|issue| issue.kind == IssueKind::Island)
        .expect("the point is an island");
    let support = island.fixes.iter().find_map(|fix| match &fix.act {
        FixAct::Run { command, params } if command.to_string() == "support.place_under" => {
            Some((command.clone(), params.clone()))
        }
        _ => None,
    });
    let (command, params) = support.expect("an island can be supported");
    scene.engine.run(&command, &params, None).unwrap();
    scene.settle();

    let bodies = scene.engine.evaluator().bodies(spike, None).unwrap();
    let tips = &bodies.supports.as_ref().expect("a support").set.tips;
    assert_eq!(tips.len(), 1);
    assert!(tips[0].spot.at.length() < 1.0, "{}", tips[0].spot.at);
}

#[test]
fn one_press_holds_a_large_overhang_all_over() {
    let test = "overhang";
    let folder =
        std::env::temp_dir().join(format!("vulcan-supports-{test}-{}", std::process::id()));
    save_resin(&folder.join("data"));
    // A table of 10 by 10 mm on a leg at each corner.
    let mut boxes = vec![(Vec3::new(0.0, 0.0, 8.0), Vec3::new(10.0, 10.0, 10.0))];
    for (x, y) in [(0.0, 0.0), (9.0, 0.0), (0.0, 9.0), (9.0, 9.0)] {
        boxes.push((Vec3::new(x, y, 0.0), Vec3::new(x + 1.0, y + 1.0, 8.0)));
    }
    let mut bench = Bench::holding(test, &boxes);
    let document = bench.engine.session().editor().document();
    let plate = document
        .objects_of_kind(&KindId::parse(scene::PLATE).unwrap())
        .next()
        .unwrap()
        .id();
    let resin = ("name", Value::Text("Grey".to_owned()));
    bench.run("plate.set_resin", &[("plate", link(plate)), resin]);
    // The areas of the listed overhangs, mm^2, with the button of the largest.
    let overhangs = |bench: &mut Bench| {
        bench.pump_until(|engine| {
            engine.is_settled() && engine.issues(plate).state == CheckState::Ready
        });
        let list = bench.engine.issues(plate);
        let mut found: Vec<_> = list
            .issues
            .iter()
            .filter_map(|issue| match issue.size {
                IssueSize::AreaMm2(area) if issue.kind == IssueKind::Overhang => {
                    Some((area, issue.fixes.first().map(|fix| fix.act.clone())))
                }
                _ => None,
            })
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found
    };
    let (area, support) = overhangs(&mut bench).swap_remove(0);
    let Some(FixAct::Run { command, params }) = support else {
        panic!("an overhang can be supported");
    };
    let entries = |bench: &Bench| bench.engine.session().editor().history().undo_len();
    let before = entries(&bench);

    bench.engine.run(&command, &params, None).unwrap();

    // Looked for first, so that the job has ended when the list is read.
    bench.pump_until(|engine| {
        let mut jobs = engine.jobs().iter();
        !jobs.any(|job| job.state == crate::JobState::Running) && engine.is_settled()
    });
    let left = overhangs(&mut bench);
    assert_eq!(entries(&bench), before + 1);
    assert!(left.is_empty(), "{area}: {left:?}");
    bench.close();
}

/// A table of 30 by 30 mm, its top 8 mm up, on a leg of 2 by 2 mm at each corner.
fn table(test: &str) -> (Bench, ObjectId) {
    let folder =
        std::env::temp_dir().join(format!("vulcan-supports-{test}-{}", std::process::id()));
    save_resin(&folder.join("data"));
    let mut boxes = vec![(Vec3::new(0.0, 0.0, 8.0), Vec3::new(30.0, 30.0, 10.0))];
    for (x, y) in [(0.0, 0.0), (28.0, 0.0), (0.0, 28.0), (28.0, 28.0)] {
        boxes.push((Vec3::new(x, y, 0.0), Vec3::new(x + 2.0, y + 2.0, 8.0)));
    }
    let mut bench = Bench::holding(test, &boxes);
    let document = bench.engine.session().editor().document();
    let plate = document
        .objects_of_kind(&KindId::parse(scene::PLATE).unwrap())
        .next()
        .unwrap()
        .id();
    let resin = ("name", Value::Text("Grey".to_owned()));
    bench.run("plate.set_resin", &[("plate", link(plate)), resin]);
    (bench, plate)
}

/// Presses for a support under the table at each of `across` by `along`, millimetres from its
/// lowest corner.
fn hold(bench: &mut Bench, across: &[f64], along: &[f64]) {
    let model = bench.model();
    let low = bench.engine.world_box(model).unwrap().min;
    let places = across
        .iter()
        .flat_map(|&x| along.iter().map(move |&y| DVec3::new(x, y, 8.0)))
        .map(|at| Value::Point3(low + at))
        .collect();
    let params = [("model", link(model)), ("at", Value::List(places))];
    bench.run("support.place_under", &params);
}

#[test]
fn a_flat_underside_is_held_by_supports_as_far_apart_as_the_rules_put_them() {
    let (mut bench, plate) = table("spacing");
    let every_4_mm = [0.5, 4.5, 8.5, 12.5, 16.5, 20.5, 24.5, 29.5];
    // Supports all over, with a strip of 12 mm without any, and ending 9.5 mm short of an edge.
    for (across, listed) in [
        (&every_4_mm[..], false),
        (&[0.5, 4.5, 8.5, 20.5, 24.5, 29.5][..], true),
        (&every_4_mm[..6], true),
    ] {
        hold(&mut bench, across, &every_4_mm);
        bench.pump_until(|engine| {
            engine.is_settled() && engine.issues(plate).state == CheckState::Ready
        });
        let list = bench.engine.issues(plate);
        let found = list.issues.iter();
        let overhangs = found.filter(|issue| issue.kind == IssueKind::Overhang);
        assert_eq!(overhangs.count() > 0, listed, "supports at {across:?}");
        bench.run("edit.undo", &[]);
    }
    bench.close();
}

/// The width of what the supports of `model` print, its raft included.
fn supports_width(bench: &Bench, model: ObjectId) -> f64 {
    let bodies = bench.engine.evaluator().bodies(model, None).unwrap();
    let mut bodies = bodies.bodies.iter();
    let supports = bodies.find(|body| body.role == BodyRole::Support).unwrap();
    let bounds = supports.mesh.bounds().unwrap();
    bounds.max.x - bounds.min.x
}

/// How many warnings the steps of `model` give.
fn warnings(bench: &Bench, model: ObjectId) -> usize {
    let document = bench.engine.session().editor().document();
    scene::steps_of(document, model)
        .into_iter()
        .map(|step| bench.engine.evaluator().state(model, step).warnings.len())
        .sum()
}

#[test]
fn a_support_under_a_standing_model_keeps_the_raft_for_when_it_is_lifted() {
    let (mut bench, _) = table("raft");
    hold(&mut bench, &[5.0, 25.0], &[15.0]);
    let model = bench.model();
    let document = bench.engine.session().editor().document();
    let step = scene::steps_of(document, model)
        .into_iter()
        .find(|&step| {
            *document.object(step).unwrap().kind() == KindId::parse(scene::SUPPORTS).unwrap()
        })
        .unwrap();
    // Standing, there is no raft and nothing to say of it.
    assert_eq!(warnings(&bench, model), 0);
    assert!(supports_width(&bench, model) < 30.0);

    let lift = |bench: &mut Bench, mm: f64| {
        let set = [
            ("step", link(step)),
            ("name", Value::Text("lift".to_owned())),
            ("value", Value::mm(mm)),
        ];
        bench.run("step.set", &set);
    };
    lift(&mut bench, 5.0);
    // The raft reaches past the table of 30 mm.
    assert!(supports_width(&bench, model) > 30.0);
    assert_eq!(warnings(&bench, model), 0);

    lift(&mut bench, 0.5);
    assert!(warnings(&bench, model) > 0);
    bench.close();
}

/// Runs a command without waiting for its job.
fn press(bench: &mut Bench, command: &str, settings: &[(&str, Value)]) {
    let settings: ParamValues = settings
        .iter()
        .map(|(id, value)| (name(id), value.clone()))
        .collect();
    bench.engine.run(&cmd(command), &settings, None).unwrap();
}

/// Every model of the project.
fn models(bench: &Bench) -> Vec<ObjectId> {
    let document = bench.engine.session().editor().document();
    document
        .objects_of_kind(&KindId::parse(scene::MODEL).unwrap())
        .map(|model| model.id())
        .collect()
}

/// The places under the top of each of `models`, as `support.place_all` takes them.
fn under_each(bench: &Bench, models: &[ObjectId]) -> [(&'static str, Value); 2] {
    let (mut each, mut at) = (Vec::new(), Vec::new());
    for &model in models {
        let low = bench.engine.world_box(model).unwrap().min;
        for x in [5.0, 25.0] {
            each.push(model);
            at.push(Value::Point3(low + DVec3::new(x, 15.0, 8.0)));
        }
    }
    [("models", Value::RefList(each)), ("at", Value::List(at))]
}

/// Waits for every job, then counts the tips of each model.
fn tips(bench: &mut Bench) -> Vec<usize> {
    bench.pump_until(|engine| {
        let mut jobs = engine.jobs().iter();
        !jobs.any(|job| job.state == crate::JobState::Running) && engine.is_settled()
    });
    models(bench)
        .into_iter()
        .map(|model| {
            let bodies = bench.engine.evaluator().bodies(model, None).unwrap();
            let supports = bodies.supports.as_ref();
            supports.map_or(0, |supports| supports.set.tips.len())
        })
        .collect()
}

#[test]
fn linked_copies_get_each_support_once() {
    let (mut bench, _) = table("linked");
    let original = bench.model();
    bench.run(
        "object.copy",
        &[("objects", Value::RefList(vec![original]))],
    );
    let both = models(&bench);
    // Turned a quarter, as filling the plate may turn a copy, its places fall on other spots.
    let turn = [
        ("objects", Value::RefList(vec![both[1]])),
        (
            "by",
            Value::Rotation(DVec3::Z * std::f64::consts::FRAC_PI_2),
        ),
    ];
    bench.run("object.turn", &turn);
    let all = under_each(&bench, &both);
    let low = bench.engine.world_box(original).unwrap().min;
    let places = [5.0, 25.0].map(|x| Value::Point3(low + DVec3::new(x, 15.0, 8.0)));
    let one = [
        ("model", link(original)),
        ("at", Value::List(places.to_vec())),
    ];

    // Each press is made before the one before it is done.
    press(&mut bench, "support.place_all", &all);
    press(&mut bench, "support.place_all", &all);
    press(&mut bench, "support.place_under", &one);

    assert_eq!(tips(&mut bench), [2, 2]);
    bench.close();
}

#[test]
fn supports_under_several_models_are_one_undo() {
    let (mut bench, _) = table("several");
    let original = bench.model();
    bench.run(
        "object.copy",
        &[("objects", Value::RefList(vec![original]))],
    );
    let copy = models(&bench)[1];
    bench.run(
        "object.separate",
        &[("objects", Value::RefList(vec![copy]))],
    );
    let entries = |bench: &Bench| bench.engine.session().editor().history().undo_len();
    let before = entries(&bench);
    let all = under_each(&bench, &models(&bench));

    press(&mut bench, "support.place_all", &all);

    assert_eq!(tips(&mut bench), [2, 2]);
    assert_eq!(entries(&bench), before + 1);
    bench.run("edit.undo", &[]);
    assert_eq!(tips(&mut bench), [0, 0]);
    bench.close();
}

#[test]
fn a_press_supports_a_place_whose_hand_made_support_has_lost_its_own() {
    // A table with a thin pin that ends just under the middle of its top.
    let mut boxes = vec![(Vec3::new(0.0, 0.0, 8.0), Vec3::new(30.0, 30.0, 10.0))];
    for (x, y) in [(0.0, 0.0), (28.0, 0.0), (0.0, 28.0), (28.0, 28.0)] {
        boxes.push((Vec3::new(x, y, 0.0), Vec3::new(x + 2.0, y + 2.0, 8.0)));
    }
    boxes.push((Vec3::new(14.7, 14.7, 0.0), Vec3::new(15.3, 15.3, 7.9)));
    let mut bench = Bench::holding("lost-place", &boxes);
    let model = bench.model();
    let spot = |x: f64| Value::Spot {
        at: DVec3::new(x, 15.0, 8.0),
        facing: -DVec3::Z,
        origin: 0,
    };
    bench.run("support.place", &[("spot", spot(5.0))]);
    let document = bench.engine.session().editor().document();
    let step = scene::steps_of(document, model)
        .into_iter()
        .rfind(|&step| {
            let kind = document.object(step).unwrap().kind().to_string();
            kind == scene::EDIT_SUPPORTS
        })
        .unwrap();
    // A straight support has no room above the pin.
    let values = ParamValues::from([
        (name("spot"), spot(15.0)),
        (name("type"), Value::Text("Medium".to_owned())),
        (name("shape"), Value::Choice("vertical".to_owned())),
    ]);
    bench.add_item(step, "edits", "add", &values);
    let tips = |bench: &Bench| {
        let bodies = bench.engine.evaluator().bodies(model, None).unwrap();
        bodies.supports.as_ref().unwrap().set.tips.len()
    };
    assert_eq!(tips(&bench), 1);

    let low = bench.engine.world_box(model).unwrap();
    let at = Value::Point3(low.centre().with_z(low.max.z - 2.0));
    bench.run(
        "support.place_under",
        &[("model", link(model)), ("at", Value::List(vec![at]))],
    );

    assert_eq!(tips(&bench), 2);
    bench.close();
}
