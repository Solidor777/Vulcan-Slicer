// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::{KindId, ObjectId, Value, scene};
use vulcan_io::write_stl;

use crate::checks::CheckState;
use crate::fixtures::{Scene, link};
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

#[test]
fn a_support_under_a_model_that_stands_brings_no_raft_to_warn_of() {
    let (mut bench, _) = table("no-raft");
    hold(&mut bench, &[15.0], &[15.0]);
    let model = bench.model();
    let document = bench.engine.session().editor().document();
    let warnings: Vec<_> = scene::steps_of(document, model)
        .into_iter()
        .flat_map(|step| bench.engine.evaluator().state(model, step).warnings)
        .collect();
    assert!(warnings.is_empty(), "{warnings:?}");
    bench.close();
}
