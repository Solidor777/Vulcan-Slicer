// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for reading supports over control.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use vulcan_graph::project::value_from_json;
use vulcan_graph::{ParamValues, Value, built_in_name as name};

use crate::control::PendingCall;
use crate::control::json::request_from_json;
use crate::supports::ghost::tests::Cube;

/// What a remote program reads with `read_supports` and `arguments`.
fn read(cube: &mut Cube, arguments: Json) -> Json {
    let request = request_from_json("read_supports", &arguments).unwrap();
    let (send, got) = mpsc::channel();
    cube.engine.answer(PendingCall {
        request,
        on_reply: Box::new(move |reply| send.send(reply).unwrap()),
    });
    let deadline = Instant::now() + Duration::from_secs(60);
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
    let mut cube = Cube::new("read");
    let models = Value::RefList(vec![cube.model]);
    cube.run("support.add", &[("models", models)]);
    let model = cube.model.raw();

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
    assert_eq!(edited["edits"], json!([{ "edit": 1, "state": "held" }]));
    cube.close();
}
