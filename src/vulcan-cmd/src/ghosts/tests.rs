// SPDX-License-Identifier: AGPL-3.0-only
use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::{ObjectId, Value, built_in_name as name};

use super::*;
use crate::fixtures::{Scene, link, spot};

/// Whether `point` lies on a face of `mesh`, within 1 micrometre.
fn lies_on(mesh: &Mesh, point: DVec3) -> bool {
    (0..mesh.faces.len()).any(|face| {
        let [a, b, c] = mesh.corners(face).map(Vec3::as_dvec3);
        let normal = (b - a).cross(c - a).normalize_or_zero();
        let inside = [(a, b), (b, c), (c, a)].into_iter().all(|(from, to)| {
            let inwards = normal.cross(to - from).normalize_or_zero();
            inwards.dot(point - from) > -1e-3
        });
        inside && normal.dot(point - a).abs() < 1e-3
    })
}

fn ask(at: DVec3) -> HoleAsk {
    let spot = Spot {
        at,
        facing: DVec3::Z,
        origin: 0,
    };
    HoleAsk {
        spot,
        width_mm: 3.0,
        sides: None,
    }
}

/// A hollow box of 20 mm.
fn hollow(test: &str) -> (Scene, ObjectId) {
    let mut scene = Scene::new(test, &[Vec3::splat(20.0)]);
    let block = scene.models[0];
    let kind = Value::Text("step.hollow".to_owned());
    scene.run("step.add", &[("model", link(block)), ("kind", kind)]);
    (scene, block)
}

#[test]
fn the_ghost_is_the_hole_the_click_makes() {
    let (mut scene, block) = hollow("click");
    // A hole makes the step, and the model is scaled behind it.
    let first = spot(DVec3::new(14.0, 14.0, 20.0), DVec3::Z);
    scene.run("shape.add_hole", &[("model", link(block)), ("spot", first)]);
    let mut scale = vec![("objects", Value::RefList(vec![block]))];
    scale.extend(["x", "y", "z"].map(|axis| (axis, Value::number(2.0))));
    scene.run("object.scale", &scale);
    let at = DVec3::new(6.0, 6.0, 20.0);
    scene.engine.ask_hole(block, Some(ask(at)));
    scene.pump_until(|engine| engine.hole_ghost().is_some());
    let ghost = scene.engine.hole_ghost().unwrap();
    let drill = ghost.drill.clone().unwrap();

    scene.run(
        "shape.add_hole",
        &[("model", link(block)), ("spot", spot(at, DVec3::Z))],
    );

    let step = scene.step(block, "step.holes");
    let document = scene.engine.session().editor().document();
    let Some(&Value::Int(mark)) = document.object(step).unwrap().value(&name("mark")) else {
        panic!("the step has no mark");
    };
    // As drawn, behind the scale.
    let bodies = scene.engine.evaluator().bodies(block, None).unwrap();
    let part = &bodies.bodies[0];
    assert_eq!(ghost.to_plate, part.placement);
    let made: Vec<DVec3> = (0..part.mesh.faces.len())
        .filter(|&face| i64::from(part.mesh.origin(face)) == mark)
        .flat_map(|face| part.mesh.corners(face).map(Vec3::as_dvec3))
        // The corners of the second hole.
        .filter(|corner| corner.x < 10.0 && corner.y < 10.0)
        .collect();
    assert!(!made.is_empty(), "no face was drilled");
    for &corner in &made {
        assert!(lies_on(&drill, corner), "{corner}");
    }
    // The mouth of the hole is as wide as that of the ghost.
    let across = made.iter().map(|corner| corner.x).fold(f64::MIN, f64::max);
    // 3 mm on the plate are 1.5 of the model, which is twice its imported size.
    assert!((across - 6.75).abs() < 1e-3, "{across}");
}

#[test]
fn only_the_newest_ask_is_answered() {
    let (mut scene, block) = hollow("newest");
    let asks = [6.0, 10.0, 14.0].map(|x| ask(DVec3::new(x, 6.0, 20.0)));
    for one in &asks {
        scene.engine.ask_hole(block, Some(*one));
    }

    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        scene.engine.pump();
        if let Some(ghost) = scene.engine.hole_ghost() {
            assert_ne!(ghost.ask, asks[1], "an ask that had been replaced was run");
            if ghost.ask == asks[2] {
                return;
            }
        }
        assert!(Instant::now() < deadline, "the newest ask was not answered");
        std::thread::sleep(Duration::from_millis(5));
    }
}
