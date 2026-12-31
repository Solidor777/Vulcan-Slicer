// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::{Value, scene};
use vulcan_io::write_stl;

use crate::checks::CheckState;
use crate::fixtures::{Scene, link};
use crate::issues::tests::save_resin;
use crate::{FixAct, IssueKind};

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
