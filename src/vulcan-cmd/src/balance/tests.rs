// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the balance of a plate.

use std::fs;

use glam::{DAffine3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::scene::PLATE;
use vulcan_io::write_stl;

use super::*;
use crate::fixtures::{Folder, Scene};

/// Adds the box from `min` to `max` to `mesh`.
fn add_box(mesh: &mut Mesh, min: [f32; 3], max: [f32; 3]) {
    let base = mesh.vertices.len() as u32;
    let [min, max] = [min, max].map(Vec3::from_array);
    mesh.vertices.extend((0..8).map(|at: u32| {
        let pick = Vec3::new((at & 1) as f32, (at >> 1 & 1) as f32, (at >> 2) as f32);
        min + pick * (max - min)
    }));
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    mesh.faces.extend(
        sides
            .into_iter()
            .flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]])
            .map(|face| face.map(|corner| base + corner)),
    );
}

#[test]
fn a_leaning_model_is_not_stable() {
    let mut scene = Scene::new("leaning", &[]);
    let folder = std::env::temp_dir().join(format!("vulcan-balance-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let folder = Folder(folder);
    // An L on its short leg: a foot 4 mm wide under an arm that reaches 36 mm to one side.
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 0.0], [4.0, 10.0, 20.0]);
    add_box(&mut mesh, [4.0, 0.0, 10.0], [40.0, 10.0, 20.0]);
    let file = folder.0.join("leaning.stl");
    write_stl(&file, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
    let paths = Value::List(vec![Value::Path(file)]);
    scene.run("file.import", &[("paths", paths)]);
    let kind = KindId::parse(PLATE).unwrap();
    let document = scene.engine.session().editor().document();
    let plate = document.objects_of_kind(&kind).next().unwrap().id();
    scene.pump_until(|engine| engine.balance(plate).is_some());

    let balance = scene.engine.balance(plate).unwrap();
    let corner = scene.engine.world_box(scene.all()[0]).unwrap().min;
    // The foot holds 800 mm3 and the arm 3,600 mm3.
    let middle = DVec3::new(80_800.0 / 4_400.0, 5.0, 62_000.0 / 4_400.0);
    assert!(
        balance.middle.distance(corner + middle) < 1e-9,
        "{balance:?}"
    );
    let foot = [DVec2::ZERO, DVec2::new(4.0, 10.0)].map(|at| corner.truncate() + at);
    assert_eq!(balance.contact, foot);
    assert!(!balance.stable);
}

#[test]
fn a_model_that_tips_is_told_beside_one_that_stands() {
    let mut scene = Scene::new("beside", &[]);
    let folder = std::env::temp_dir().join(format!("vulcan-beside-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let folder = Folder(folder);
    // A wide low block, which holds the weight of both over itself, and the leaning L.
    let mut block = Mesh::default();
    add_box(&mut block, [0.0, 0.0, 0.0], [60.0, 60.0, 20.0]);
    let mut leaning = Mesh::default();
    add_box(&mut leaning, [0.0, 0.0, 0.0], [4.0, 10.0, 20.0]);
    add_box(&mut leaning, [4.0, 0.0, 10.0], [40.0, 10.0, 20.0]);
    let paths = [("block.stl", block), ("leaning.stl", leaning)].map(|(name, mesh)| {
        let file = folder.0.join(name);
        write_stl(&file, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
        Value::Path(file)
    });
    scene.run("file.import", &[("paths", Value::List(paths.into()))]);
    let kind = KindId::parse(PLATE).unwrap();
    let document = scene.engine.session().editor().document();
    let plate = document.objects_of_kind(&kind).next().unwrap().id();
    scene.pump_until(|engine| engine.balance(plate).is_some_and(|balance| balance.several));

    let leaning = scene.all()[1];
    scene.pump_until(|engine| engine.balance(plate).is_some_and(|it| it.model == leaning));
    assert!(!scene.engine.balance(plate).unwrap().stable);
}
