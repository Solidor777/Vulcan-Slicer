// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for reading supports over control.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use serde_json::{Value as Json, json};
use vulcan_graph::project::value_from_json;
use vulcan_graph::{ParamValues, Value, built_in_name as name};

use crate::control::PendingCall;
use crate::control::json::request_from_json;
use crate::supports::tests::Bench;

/// What a remote program reads with `read_supports` and `arguments`.
fn read(cube: &mut Bench, arguments: Json) -> Json {
    let request = request_from_json("read_supports", &arguments).unwrap();
    let (send, got) = mpsc::channel();
    cube.engine.answer(PendingCall {
        request,
        on_reply: Box::new(move |reply| send.send(reply).unwrap()),
    });
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        cube.engine.pump();
        if let Ok(reply) = got.try_recv() {
            return reply.unwrap().to_json();
        }
        assert!(Instant::now() < deadline, "no reply came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_supports_are_read_over_control() {
    let mut cube = Bench::new("read");
    let models = Value::RefList(vec![cube.model()]);
    cube.run("support.add", &[("models", models)]);
    let model = cube.model().raw();

    let ruled = read(&mut cube, json!({ "model": model, "with_tips": true }));
    let tips = ruled["tips"].as_array().unwrap();
    let count = ruled["supports"].as_u64().unwrap();
    assert!(count > 0);
    assert_eq!(tips.len() as u64, count);
    let rule = ruled["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rule| rule["tips"].as_u64().unwrap() > 0)
        .unwrap();
    let of_rule = tips
        .iter()
        .filter(|tip| tip["made_by"]["rule"] == rule["rule"]);
    assert_eq!(of_rule.count() as u64, rule["tips"].as_u64().unwrap());

    let spot = value_from_json(&tips[0]["spot"]).unwrap();
    let edits = cube.add_step("step.edit_supports");
    let removed = ParamValues::from([(name("spots"), Value::List(vec![spot]))]);
    cube.add_item(edits, "edits", "remove", &removed);
    let edited = read(&mut cube, json!({ "model": model }));
    assert_eq!(edited["supports"].as_u64().unwrap(), count - 1);
    let held = json!([{ "edit": 1, "state": "held", "missing_mm": 0.0 }]);
    assert_eq!(edited["edits"], held);
    cube.close();
}

#[test]
fn the_answers_list_fins() {
    // Two slabs with a gap between them, which a fin drawn across it stops at.
    let slabs = [
        (Vec3::ZERO, Vec3::new(15.0, 10.0, 4.0)),
        (Vec3::new(25.0, 0.0, 0.0), Vec3::new(40.0, 10.0, 4.0)),
    ];
    let mut bench = Bench::holding("read-fins", &slabs);
    let model = bench.model().raw();
    for (y, to) in [(3.0, 12.0), (7.0, 38.0)] {
        let [first, second] = [2.0, to].map(|x| Value::Spot {
            at: DVec3::new(x, y, 0.0),
            facing: -DVec3::Z,
            origin: 0,
        });
        bench.run("support.place_fin", &[("first", first), ("second", second)]);
    }

    let read = read(&mut bench, json!({ "model": model, "with_tips": true }));

    assert_eq!(read["fins"], 2);
    let fins = read["fin_list"].as_array().unwrap();
    assert_eq!(fins.len(), 2);
    let missing = |fin: &Json| fin["missing_mm"].as_f64().unwrap();
    assert_eq!(missing(&fins[0]), 0.0);
    assert!(missing(&fins[1]) > 20.0, "{}", fins[1]);
    assert_eq!(missing(&read["edits"][1]), missing(&fins[1]));
    assert_eq!(fins[0]["made_by"]["edit"], 1);
    assert!(fins[0]["tines"].as_u64().unwrap() > 0);
    bench.close();
}
