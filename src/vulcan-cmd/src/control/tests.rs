// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the control layer: reading calls from JSON, the changes between documents and the
//! channel that carries calls to the interface thread.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use serde_json::{Value as Json, json};

use vulcan_geom::anchor::AnchorState;
use vulcan_graph::history_list::{HistoryRow, RowPlace};
use vulcan_graph::project::value_from_json;
use vulcan_graph::scene::{PLATE, SLICE};
use vulcan_graph::step::PlaceFound;
use vulcan_graph::{
    Catalog, ChoiceOption, Editor, EntryId, KindId, KindSchema, Message, Object, ObjectId,
    ParamDef, ParamName, ParamSchema, ParamType, ParamValues, Unit, Value, built_in_name as name,
};
use vulcan_profile::Profile;

use super::json::{functions, request_from_json};
use super::{
    CommandInfo, CommandRan, ControlAnswer, ControlError, ControlInfo, ControlRequest,
    CrashedProject, FindPlace, FoundPlace, FoundState, KeysAction, MouseAction, MouseButton,
    ObjectChanges, ObjectFilter, PendingCall, Picture, Place, ProjectInfo, ProjectState,
    ResultInfo, Texts, ToolInfo, WaitUntil, control_channel, object_changes,
};
use crate::fixtures::{Scene, link, spot};
use crate::{CommandId, JobId, JobInfo, JobPart, JobState, KeyChord, Modifiers, PanelId, Problem};

/// The parameter name `text`.
fn pn(text: &str) -> ParamName {
    ParamName::new(text).unwrap()
}

/// The message with the key `text`.
fn msg(text: &str) -> Message {
    Message::parse(text).unwrap()
}

/// An editor whose one kind, `geo.note`, has a text.
fn note_editor() -> (Editor, KindId) {
    let note = KindId::parse("geo.note").unwrap();
    let mut catalog = Catalog::new();
    let text = def(
        "text",
        ParamType::Text {
            multiline: false,
            max_chars: 100,
        },
    );
    catalog
        .add_kind(KindSchema {
            id: note.clone(),
            label: "Note".into(),
            params: ParamSchema::new(vec![text]).unwrap(),
        })
        .unwrap();
    (Editor::new(Arc::new(catalog)), note)
}

/// One JSON example per function, in the order of functions().
fn examples() -> Vec<(&'static str, Json)> {
    vec![
        ("list_commands", json!({})),
        ("list_step_kinds", json!({})),
        (
            "run_command",
            json!({ "command": "pattern.add_rect", "params": { "width": { "mm": 100.0 } } }),
        ),
        ("list_tools", json!({})),
        (
            "set_tool",
            json!({ "tool": "view3d.pin_tool", "on": true, "options": {} }),
        ),
        (
            "read_project",
            json!({ "objects": { "kind": "pattern.piece" } }),
        ),
        ("select", json!({ "objects": [2, 3] })),
        ("list_controls", json!({})),
        (
            "mouse",
            json!({ "click": { "at": [10, 20] }, "button": "primary", "modifiers": ["Shift"] }),
        ),
        ("keys", json!({ "press": "Mod+S" })),
        ("find_point", json!({ "node": 2 })),
        ("picture", json!({ "panel": "canvas.pattern" })),
        ("wait", json!({ "until": "input_drawn", "limit_s": 5 })),
        ("list_jobs", json!({})),
        ("cancel_job", json!({ "job": 1 })),
        ("read_history", json!({})),
        ("read_result", json!({ "model": 1 })),
        ("read_profiles", json!({})),
        ("read_themes", json!({})),
        ("read_slice", json!({})),
        ("read_layer", json!({ "layer": 0 })),
        ("measure_layer", json!({ "layer": 0, "from": [1.0, 2.0] })),
        ("read_print_picture", json!({ "picture": 1 })),
        ("read_all_layers", json!({ "plate": 1 })),
        ("read_issues", json!({ "plate": 1 })),
        (
            "find_spot",
            json!({ "model": 1, "from": [0.0, 0.0, -10.0], "direction": [0.0, 0.0, 1.0] }),
        ),
        ("read_supports", json!({ "model": 1, "with_tips": true })),
    ]
}

/// Every function in the list reads its own example, and every example names a function.
#[test]
fn every_function_reads_its_own_example() {
    let examples = examples();
    let names: Vec<&str> = functions().iter().map(|function| function.name).collect();
    assert_eq!(
        names,
        examples.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    for (name, example) in &examples {
        assert!(request_from_json(name, example).is_ok(), "{name}");
    }
}

/// Makes the call and pumps until it is answered.
fn call(scene: &mut Scene, function: &str, arguments: Json) -> Result<ControlAnswer, ControlError> {
    let (sender, receiver) = mpsc::channel();
    let left = scene.engine.answer(PendingCall {
        request: request_from_json(function, &arguments).unwrap(),
        on_reply: Box::new(move |reply| sender.send(reply).unwrap()),
    });
    assert!(left.is_none(), "{function} needs a window");
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        if let Ok(reply) = receiver.try_recv() {
            return reply;
        }
        assert!(Instant::now() < deadline, "{function} was not answered");
        scene.engine.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// With a support time, `read_slice` lists both exposures of a layer and `read_layer` draws each.
#[test]
fn a_script_reads_the_times_and_one_exposure() {
    let mut scene = Scene::new("control-times", &[Vec3::splat(10.0)]);
    let model = scene.models[0];
    scene.run(
        "profile.new_from_start",
        &[("name", Value::Text("My grey".into()))],
    );
    let under = spot([5.0, 5.0, 0.0], -DVec3::Z);
    scene.run("support.place", &[("model", link(model)), ("spot", under)]);
    let document = scene.engine.session().editor().document();
    let kind = KindId::parse(SLICE).unwrap();
    let step = document.objects_of_kind(&kind).next().unwrap().id();
    let support_s = Value::Number {
        value: 10.0,
        unit: Unit::Second,
    };
    scene.run(
        "step.set",
        &[
            ("step", link(step)),
            ("name", Value::Text("support_exposure".into())),
            ("value", support_s),
        ],
    );
    scene.run("slice.run", &[]);

    let slice = call(&mut scene, "read_slice", json!({ "figures": true }));
    let slice = slice.unwrap().to_json();
    let times = &slice["times"];
    assert_eq!(times["way"], "second", "{times}");
    assert_eq!(times["lost"], json!([]));
    let [whole, later] = &times["exposures"].as_array().unwrap()[..] else {
        panic!("{times}");
    };
    let seconds = |of: &Json| of["seconds"].as_f64().unwrap();
    assert!(
        (seconds(whole) + seconds(later) - 10.0).abs() < 1e-9,
        "{times}"
    );
    assert_eq!(whole["supports"], true);
    assert_eq!(whole["models"], json!([model.raw()]));
    assert_eq!(later["supports"], true);
    assert_eq!(later["models"], json!([]));
    let added = slice["figures"]["added_s"].as_array().unwrap();
    assert_eq!(added.first().unwrap(), &json!([]), "a bottom layer");
    assert_eq!(added.last().unwrap(), &json!([seconds(later)]));

    // The top layer holds the box alone, so its later picture is blank.
    let mut picture = |exposure: u32| {
        let arguments = json!({ "layer": 100_000, "exposure": exposure });
        call(&mut scene, "read_layer", arguments)
    };
    let picture_of = |answer| match answer {
        Ok(ControlAnswer::Picture(picture)) => picture.png,
        other => panic!("no picture but {other:?}"),
    };
    assert!(picture_of(picture(0)) != picture_of(picture(1)));
    let refused = |answer| match answer {
        Err(ControlError::Refused(why)) => why,
        other => panic!("not refused but {other:?}"),
    };
    let top = slice["layers"].as_u64().unwrap() - 1;
    let two = format!("Layer {top} has 2 exposures.");
    assert_eq!(refused(picture(2)), two);
    let bottom = json!({ "layer": 0, "exposure": 1 });
    let one = refused(call(&mut scene, "read_layer", bottom));
    assert_eq!(one, "Layer 0 has 1 exposure.");
}

/// A scene with a 10 mm box on a support, whose supports are lit `support_s` seconds, on a
/// printer with the `machine` settings; sliced, and the top layer of it.
fn sliced_on_support(test: &str, machine: &[(&str, &str)], support_s: f64) -> (Scene, Json, u64) {
    let mut scene = Scene::new(test, &[Vec3::splat(10.0)]);
    let model = scene.models[0];
    let document = scene.engine.session().editor().document();
    let id_of = |kind: &str| {
        let kind = KindId::parse(kind).unwrap();
        document.objects_of_kind(&kind).next().unwrap().id()
    };
    let (plate, step) = (id_of(PLATE), id_of(SLICE));
    let held = document.object(plate).unwrap();
    let Some(Value::Text(text)) = held.value(&name("machine")) else {
        panic!("the plate has no machine");
    };
    let mut profile = Profile::from_text(text).unwrap();
    for &(setting, value) in machine {
        let setting = ParamName::new(setting).unwrap();
        let value = match profile.values.get(&setting) {
            Some(Value::Text(_)) => Value::Text(value.to_owned()),
            _ => Value::Choice(value.to_owned()),
        };
        profile.set(&setting, value).unwrap();
    }
    scene.run(
        "object.set",
        &[
            ("objects", Value::RefList(vec![plate])),
            ("name", Value::Text("machine".into())),
            ("value", Value::Text(profile.to_text())),
        ],
    );
    scene.run(
        "profile.new_from_start",
        &[("name", Value::Text("My grey".into()))],
    );
    let under = spot([5.0, 5.0, 0.0], -DVec3::Z);
    scene.run("support.place", &[("model", link(model)), ("spot", under)]);
    let support_s = Value::Number {
        value: support_s,
        unit: Unit::Second,
    };
    scene.run(
        "step.set",
        &[
            ("step", link(step)),
            ("name", Value::Text("support_exposure".into())),
            ("value", support_s),
        ],
    );
    scene.run("slice.run", &[]);
    let slice = call(&mut scene, "read_slice", json!({}));
    let slice = slice.unwrap().to_json();
    let top = slice["layers"].as_u64().unwrap() - 1;
    (scene, slice, top)
}

#[test]
fn a_layer_lit_again_has_no_exposure_for_a_blank_picture() {
    let ctb = [("file_type", "ctb"), ("file_ending", "ctb")];
    let (mut scene, slice, top) = sliced_on_support("control-again", &ctb, 10.0);
    assert_eq!(slice["times"]["way"], "again");

    // The top layer holds the box alone, so the file lights it once.
    let arguments = json!({ "layer": top, "exposure": 1 });
    let refused = call(&mut scene, "read_layer", arguments);

    let Err(ControlError::Refused(why)) = refused else {
        panic!("not refused but {refused:?}");
    };
    assert_eq!(why, format!("Layer {top} has 1 exposure."));
}

#[test]
fn a_script_reads_a_support_time_that_comes_out_the_same() {
    let pws = [
        ("file_type", "anycubic"),
        ("file_version", "1"),
        ("file_ending", "pws"),
        ("times_in_layer", "grey"),
    ];
    // The start resin lights the model 3 s, and the file has no grey for 2.9 s of 3 s.
    let (_scene, slice, _) = sliced_on_support("control-same", &pws, 2.9);

    assert_eq!(slice["times"]["lost"], json!([]));
    let left_out = slice["left_out"].as_array().unwrap();
    assert!(left_out.contains(&json!("support_exposure")), "{slice}");
}

/// A function that does not exist and a field that does not fit are named in the error.
#[test]
fn an_unknown_function_and_a_wrong_field_are_named() {
    assert_eq!(
        request_from_json("fly", &json!({})),
        Err(ControlError::UnknownFunction("fly".into()))
    );
    assert!(matches!(
        request_from_json("wait", &json!({"until": "input_drawn", "limit_s": 0})),
        Err(ControlError::BadRequest(m)) if m.contains("limit_s")
    ));
    assert!(matches!(
        request_from_json("list_tools", &json!({"extra": 1})),
        Err(ControlError::BadRequest(m)) if m.contains("extra")
    ));
}

/// Added, changed and removed objects are told apart by id and by value.
#[test]
fn object_changes_names_added_changed_and_removed() {
    let (mut editor, note) = note_editor();
    let values = |text: &str| ParamValues::from([(pn("text"), Value::Text(text.into()))]);
    let label = msg("geo.add_note");
    let (a, b) = editor
        .edit(&label, None, |tx| {
            Ok::<_, vulcan_graph::EditError>((
                tx.insert(&note, values("a"))?,
                tx.insert(&note, values("b"))?,
            ))
        })
        .unwrap();
    let before = editor.document().clone();
    let c = editor
        .edit(&label, None, |tx| {
            tx.remove(a)?;
            tx.set(b, &pn("text"), Value::Text("changed".into()))?;
            tx.insert(&note, values("c"))
        })
        .unwrap();
    assert_eq!(
        object_changes(&before, editor.document()),
        ObjectChanges {
            added: vec![c],
            changed: vec![b],
            removed: vec![a]
        }
    );
}

/// A send from another thread wakes the queue once per call and the calls come out oldest first.
#[test]
fn a_send_from_another_thread_wakes_the_queue_and_keeps_order() {
    let (handle, mut queue) = control_channel();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&woken);
    queue.set_waker(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    std::thread::spawn(move || {
        handle.send(ControlRequest::ListTools, |_| {});
        handle.send(ControlRequest::ListCommands, |_| {});
    })
    .join()
    .unwrap();
    let taken: Vec<ControlRequest> = queue.take().into_iter().map(|call| call.request).collect();
    assert_eq!(
        (woken.load(Ordering::SeqCst), taken),
        (
            2,
            vec![ControlRequest::ListTools, ControlRequest::ListCommands]
        )
    );
    assert!(queue.take().is_empty());
}

/// Asking to release the held buttons and keys wakes the queue and is seen once.
#[test]
fn a_release_request_wakes_the_queue_and_is_seen_once() {
    let (handle, mut queue) = control_channel();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&woken);
    queue.set_waker(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    assert!(!queue.take_release_held());
    handle.release_held();
    assert_eq!(woken.load(Ordering::SeqCst), 1);
    assert!(queue.take_release_held());
    assert!(!queue.take_release_held());
}

/// An object id.
fn oid(raw: u64) -> ObjectId {
    ObjectId::from_raw(raw).unwrap()
}

/// A key chord.
fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap()
}

/// A request read from its JSON form.
fn read(function: &str, arguments: Json) -> ControlRequest {
    request_from_json(function, &arguments).unwrap_or_else(|error| panic!("{function}: {error}"))
}

/// Every form of every request reads into the request it stands for, defaults included.
#[test]
fn every_form_of_every_request_reads_into_its_request() {
    let at = Place::At([10.0, 20.0]);
    let named = || Place::Control("File".into());
    let primary = MouseButton::Primary;
    let none = Modifiers::default();
    let mouse = |action, modifiers| ControlRequest::Mouse { action, modifiers };
    let wait = |until, limit_s| ControlRequest::Wait { until, limit_s };
    let cases: Vec<(&str, Json, ControlRequest)> = vec![
        ("list_commands", json!({}), ControlRequest::ListCommands),
        ("list_tools", json!({}), ControlRequest::ListTools),
        ("list_controls", json!({}), ControlRequest::ListControls),
        (
            "run_command",
            json!({ "command": "pattern.add_rect" }),
            ControlRequest::RunCommand {
                command: CommandId::parse("pattern.add_rect").unwrap(),
                params: ParamValues::new(),
            },
        ),
        (
            "run_command",
            json!({ "command": "pattern.add_rect", "params": { "width": { "mm": 100 }, "name": { "text": "a" } } }),
            ControlRequest::RunCommand {
                command: CommandId::parse("pattern.add_rect").unwrap(),
                params: ParamValues::from([
                    (pn("width"), Value::mm(100.0)),
                    (pn("name"), Value::Text("a".into())),
                ]),
            },
        ),
        (
            "set_tool",
            json!({ "tool": "view3d.pin_tool", "on": false }),
            ControlRequest::SetTool {
                tool: "view3d.pin_tool".into(),
                on: false,
                options: ParamValues::new(),
            },
        ),
        (
            "read_project",
            json!({}),
            ControlRequest::ReadProject {
                objects: ObjectFilter::All,
            },
        ),
        (
            "read_project",
            json!({ "objects": "all" }),
            ControlRequest::ReadProject {
                objects: ObjectFilter::All,
            },
        ),
        (
            "read_project",
            json!({ "objects": { "kind": "pattern.piece" } }),
            ControlRequest::ReadProject {
                objects: ObjectFilter::Kind(KindId::parse("pattern.piece").unwrap()),
            },
        ),
        (
            "read_project",
            json!({ "objects": { "ids": [1, 7] } }),
            ControlRequest::ReadProject {
                objects: ObjectFilter::Ids(vec![oid(1), oid(7)]),
            },
        ),
        (
            "select",
            json!({ "objects": [] }),
            ControlRequest::Select { objects: vec![] },
        ),
        (
            "select",
            json!({ "objects": [2, 3] }),
            ControlRequest::Select {
                objects: vec![oid(2), oid(3)],
            },
        ),
        (
            "mouse",
            json!({ "move": { "at": [10, 20] } }),
            mouse(MouseAction::Move(at.clone()), none),
        ),
        (
            "mouse",
            json!({ "move": { "control": "File" } }),
            mouse(MouseAction::Move(named()), none),
        ),
        (
            "mouse",
            json!({ "press": { "at": [10, 20] }, "button": "middle" }),
            mouse(MouseAction::Press(at.clone(), MouseButton::Middle), none),
        ),
        (
            "mouse",
            json!({ "release": { "at": [10, 20] }, "button": "secondary" }),
            mouse(
                MouseAction::Release(at.clone(), MouseButton::Secondary),
                none,
            ),
        ),
        (
            "mouse",
            json!({ "click": { "at": [10, 20] } }),
            mouse(MouseAction::Click(at.clone(), primary), none),
        ),
        (
            "mouse",
            json!({ "click": { "control": "File" }, "modifiers": ["Mod", "Ctrl", "Alt", "Shift"] }),
            mouse(
                MouseAction::Click(named(), primary),
                Modifiers {
                    command: true,
                    control: true,
                    alt: true,
                    shift: true,
                },
            ),
        ),
        (
            "mouse",
            json!({ "click": { "at": [10, 20] }, "modifiers": ["shift"] }),
            mouse(
                MouseAction::Click(at.clone(), primary),
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
            ),
        ),
        (
            "mouse",
            json!({ "double_click": { "at": [10, 20] }, "button": "secondary", "modifiers": [] }),
            mouse(
                MouseAction::DoubleClick(at.clone(), MouseButton::Secondary),
                none,
            ),
        ),
        (
            "mouse",
            json!({ "drag": { "points": [[1, 2], [3, 4], [5, 6]] } }),
            mouse(
                MouseAction::Drag {
                    points: vec![[1.0, 2.0], [3.0, 4.0], [5.0, 6.0]],
                    button: primary,
                },
                none,
            ),
        ),
        (
            "mouse",
            json!({ "drag": { "points": [[1, 2], [3, 4]] }, "button": "middle" }),
            mouse(
                MouseAction::Drag {
                    points: vec![[1.0, 2.0], [3.0, 4.0]],
                    button: MouseButton::Middle,
                },
                none,
            ),
        ),
        (
            "mouse",
            json!({ "wheel": { "at": [10, 20], "by": [0, -3] } }),
            mouse(
                MouseAction::Wheel {
                    at: at.clone(),
                    by: [0.0, -3.0],
                },
                none,
            ),
        ),
        (
            "mouse",
            json!({ "wheel": { "control": "File", "by": [1, 0] } }),
            mouse(
                MouseAction::Wheel {
                    at: named(),
                    by: [1.0, 0.0],
                },
                none,
            ),
        ),
        (
            "keys",
            json!({ "press": "Mod+S" }),
            ControlRequest::Keys(KeysAction::Press(chord("Mod+S"))),
        ),
        (
            "keys",
            json!({ "down": "Shift+A" }),
            ControlRequest::Keys(KeysAction::Down(chord("Shift+A"))),
        ),
        (
            "keys",
            json!({ "up": "Shift+A" }),
            ControlRequest::Keys(KeysAction::Up(chord("Shift+A"))),
        ),
        (
            "keys",
            json!({ "type": "hello" }),
            ControlRequest::Keys(KeysAction::Type("hello".into())),
        ),
        (
            "find_point",
            json!({ "world": [1, 2, 3] }),
            ControlRequest::FindPoint(FindPlace::World([1.0, 2.0, 3.0])),
        ),
        (
            "find_point",
            json!({ "node": 4 }),
            ControlRequest::FindPoint(FindPlace::Node(oid(4))),
        ),
        (
            "picture",
            json!({}),
            ControlRequest::Picture { panel: None },
        ),
        (
            "picture",
            json!({ "panel": "canvas.pattern" }),
            ControlRequest::Picture {
                panel: Some(PanelId::parse("canvas.pattern").unwrap()),
            },
        ),
        (
            "wait",
            json!({ "until": "input_drawn" }),
            wait(WaitUntil::InputDrawn, 30.0),
        ),
        (
            "wait",
            json!({ "until": "steps_ready", "limit_s": 600 }),
            wait(WaitUntil::StepsReady, 600.0),
        ),
        (
            "wait",
            json!({ "until": { "job_done": 3 } }),
            wait(WaitUntil::JobDone(3), 30.0),
        ),
        (
            "wait",
            json!({ "until": { "seconds": 0 }, "limit_s": 0.5 }),
            wait(WaitUntil::Seconds(0.0), 0.5),
        ),
        (
            "wait",
            json!({ "until": { "seconds": 600 } }),
            wait(WaitUntil::Seconds(600.0), 30.0),
        ),
        ("list_jobs", json!({}), ControlRequest::ListJobs),
        (
            "cancel_job",
            json!({ "job": 3 }),
            ControlRequest::CancelJob { job: 3 },
        ),
        ("read_history", json!({}), ControlRequest::ReadHistory),
        (
            "read_result",
            json!({ "model": 1 }),
            ControlRequest::ReadResult {
                model: oid(1),
                step: None,
            },
        ),
        (
            "read_result",
            json!({ "model": 1, "step": 2 }),
            ControlRequest::ReadResult {
                model: oid(1),
                step: Some(oid(2)),
            },
        ),
    ];
    for (function, arguments, expected) in cases {
        assert_eq!(
            read(function, arguments.clone()),
            expected,
            "{function} {arguments}"
        );
    }
}

/// A wrong request is refused with an error that names the function and the field.
#[test]
fn a_wrong_request_is_refused_naming_the_field() {
    let cases: Vec<(&str, Json, &str)> = vec![
        ("list_tools", json!([]), "arguments"),
        ("list_commands", json!({ "extra": 1 }), "extra"),
        ("run_command", json!({}), "command"),
        ("run_command", json!({ "command": 5 }), "command"),
        (
            "run_command",
            json!({ "command": "Not A Command" }),
            "command",
        ),
        (
            "run_command",
            json!({ "command": "a.b", "params": [] }),
            "params",
        ),
        (
            "run_command",
            json!({ "command": "a.b", "params": { "width": 5 } }),
            "params.width",
        ),
        (
            "run_command",
            json!({ "command": "a.b", "params": { "Bad Name": { "mm": 1 } } }),
            "params.Bad Name",
        ),
        ("set_tool", json!({ "on": true }), "tool"),
        ("set_tool", json!({ "tool": "t" }), "on"),
        ("set_tool", json!({ "tool": "t", "on": "yes" }), "on"),
        (
            "set_tool",
            json!({ "tool": "t", "on": true, "options": 3 }),
            "options",
        ),
        ("read_project", json!({ "objects": "some" }), "objects"),
        (
            "read_project",
            json!({ "objects": { "kind": 1 } }),
            "objects.kind",
        ),
        (
            "read_project",
            json!({ "objects": { "ids": [0] } }),
            "objects.ids",
        ),
        (
            "read_project",
            json!({ "objects": { "ids": [1], "kind": "a.b" } }),
            "objects",
        ),
        ("select", json!({}), "objects"),
        ("cancel_job", json!({ "job": "a" }), "job"),
        ("read_result", json!({}), "model"),
        ("select", json!({ "objects": [0] }), "objects"),
        ("select", json!({ "objects": 3 }), "objects"),
        ("mouse", json!({}), "click"),
        (
            "mouse",
            json!({ "click": { "at": [1, 2] }, "move": { "at": [1, 2] } }),
            "click",
        ),
        (
            "mouse",
            json!({ "click": { "at": [1, 2] }, "button": "left" }),
            "button",
        ),
        (
            "mouse",
            json!({ "click": { "at": [1, 2] }, "modifiers": ["Hyper"] }),
            "modifiers",
        ),
        (
            "mouse",
            json!({ "click": { "at": [1, 2] }, "modifiers": "Shift" }),
            "modifiers",
        ),
        ("mouse", json!({ "click": {} }), "click"),
        ("mouse", json!({ "click": { "at": [1] } }), "click"),
        ("mouse", json!({ "click": { "at": [1, "a"] } }), "click"),
        (
            "mouse",
            json!({ "click": { "at": [1, 2], "control": "File" } }),
            "click",
        ),
        ("mouse", json!({ "click": 5 }), "click"),
        ("mouse", json!({ "drag": { "points": [[1, 2]] } }), "drag"),
        ("mouse", json!({ "drag": {} }), "drag"),
        (
            "mouse",
            json!({ "drag": { "points": [[1, 2], [3]] } }),
            "drag.points",
        ),
        ("mouse", json!({ "wheel": { "at": [1, 2] } }), "wheel"),
        (
            "mouse",
            json!({ "wheel": { "at": [1, 2], "by": [1] } }),
            "wheel.by",
        ),
        ("mouse", json!({ "wheel": { "by": [1, 2] } }), "wheel"),
        (
            "mouse",
            json!({ "click": { "at": [1, 2] }, "extra": 1 }),
            "extra",
        ),
        ("keys", json!({}), "press"),
        ("keys", json!({ "press": "A", "up": "A" }), "press"),
        ("keys", json!({ "press": "Mod+" }), "press"),
        ("keys", json!({ "type": 5 }), "type"),
        ("find_point", json!({}), "world"),
        ("find_point", json!({ "world": [1, 2] }), "world"),
        ("find_point", json!({ "world": [1, 2, "a"] }), "world"),
        ("find_point", json!({ "node": 0 }), "node"),
        ("picture", json!({ "panel": 5 }), "panel"),
        ("picture", json!({ "panel": "Not A Panel" }), "panel"),
        ("wait", json!({}), "until"),
        ("wait", json!({ "until": "later" }), "until"),
        ("wait", json!({ "until": { "seconds": -1 } }), "until"),
        ("wait", json!({ "until": { "seconds": 601 } }), "until"),
        ("wait", json!({ "until": { "seconds": 1e300 } }), "until"),
        ("wait", json!({ "until": { "seconds": "a" } }), "until"),
        (
            "wait",
            json!({ "until": "input_drawn", "limit_s": 0 }),
            "limit_s",
        ),
        (
            "wait",
            json!({ "until": "input_drawn", "limit_s": -2 }),
            "limit_s",
        ),
        (
            "wait",
            json!({ "until": "input_drawn", "limit_s": 601 }),
            "limit_s",
        ),
        (
            "wait",
            json!({ "until": "input_drawn", "limit_s": "5" }),
            "limit_s",
        ),
    ];
    for (function, arguments, field) in cases {
        match request_from_json(function, &arguments) {
            Err(ControlError::BadRequest(message)) => {
                assert!(
                    message.starts_with(&format!("{function}: ")) && message.contains(field),
                    "{function} {arguments}: {message}"
                );
            }
            other => panic!("{function} {arguments}: {other:?}"),
        }
    }
}

/// A definition of a parameter without a default.
fn def(name: &str, ty: ParamType) -> ParamDef {
    ParamDef {
        name: pn(name),
        label: name.into(),
        ty,
        default: None,
        help: String::new(),
    }
}

/// Every parameter type shows a form in the command listing, and a value written in that form is
/// read and passes the parameter's own check; a mesh and the any-type show none.
#[test]
fn a_parameter_listing_shows_the_form_a_value_is_written_in() {
    let number = |unit| ParamType::Number {
        unit,
        min: -10.0,
        max: 1000.0,
    };
    let defs = vec![
        def("flag", ParamType::Bool),
        def("count", ParamType::Int { min: -5, max: 5 }),
        def("plain", number(Unit::Dimensionless)),
        def("length", number(Unit::Millimetre)),
        def("angle", number(Unit::Radian)),
        def(
            "label",
            ParamType::Text {
                multiline: false,
                max_chars: 10,
            },
        ),
        def(
            "side",
            ParamType::Choice {
                options: vec![
                    ChoiceOption {
                        id: "left".into(),
                        label: "Left".into(),
                    },
                    ChoiceOption {
                        id: "right".into(),
                        label: "Right".into(),
                    },
                ],
            },
        ),
        def("spot3", ParamType::Point3),
        def("turn", ParamType::Rotation),
        def(
            "target",
            ParamType::Ref {
                kinds: vec![],
                optional: true,
            },
        ),
        def("targets", ParamType::RefList { kinds: vec![] }),
        def(
            "file",
            ParamType::FilePath {
                save: false,
                extensions: vec![],
            },
        ),
        def("shape", ParamType::Mesh),
        def(
            "points",
            ParamType::List {
                item: Box::new(ParamType::Point3),
                min_len: 0,
                max_len: 3,
            },
        ),
        def("anything", ParamType::Any),
    ];
    let schema = ParamSchema::new(defs.clone()).unwrap();
    let info = CommandInfo {
        id: "geo.all".into(),
        label: "All".into(),
        params: schema,
        shortcut: None,
        can_run: true,
        reason: None,
        job: false,
    };
    let listed = ControlAnswer::Commands(vec![info]).to_json();
    let params = listed["commands"][0]["params"].as_array().unwrap();
    assert_eq!(params.len(), defs.len());
    for (param, def) in params.iter().zip(&defs) {
        let name = def.name.as_str();
        assert_eq!(param["name"], json!(name));
        match param.get("write") {
            Some(form) => {
                let value = value_from_json(form).unwrap_or_else(|| panic!("{name}: not a value"));
                assert_eq!(def.check(&value), Ok(()), "{name}");
            }
            None => assert!(matches!(def.ty, ParamType::Mesh | ParamType::Any), "{name}"),
        }
    }
    let form = |name: &str| params.iter().find(|p| p["name"] == name).unwrap().clone();
    assert_eq!(form("plain")["write"], json!({ "number": 0.0 }));
    assert!(form("plain").get("unit").is_none());
    assert_eq!(form("length")["write"], json!({ "mm": 0.0 }));
    assert_eq!(form("angle")["write"], json!({ "rad": 0.0 }));
    assert_eq!(form("side")["write"], json!({ "choice": "left" }));
    assert_eq!(
        form("points")["write"],
        json!({ "list": [{ "point3_mm": [0.0, 0.0, 0.0] }] })
    );
    assert_eq!(form("target")["write"], json!({ "ref": 1 }));
}

/// A parameter listing carries the type tag, range, choices and default.
#[test]
fn a_parameter_listing_carries_tag_range_choices_and_default() {
    let mut width = def(
        "width",
        ParamType::Number {
            unit: Unit::Millimetre,
            min: 1.0,
            max: 9.0,
        },
    );
    width.default = Some(Value::mm(5.0));
    let side = def(
        "side",
        ParamType::Choice {
            options: vec![ChoiceOption {
                id: "left".into(),
                label: "Left".into(),
            }],
        },
    );
    let count = def("count", ParamType::Int { min: 0, max: 3 });
    let schema = ParamSchema::new(vec![width, side, count]).unwrap();
    let tool = ToolInfo {
        id: "geo.t".into(),
        label: "T".into(),
        options: schema,
        on: true,
    };
    let listed = ControlAnswer::Tools(vec![tool]).to_json();
    assert_eq!(
        listed,
        json!({ "tools": [{
            "id": "geo.t", "label": "T", "on": true,
            "options": [
                { "name": "width", "help": "", "type": "number", "unit": "mm", "min": 1.0, "max": 9.0,
                  "write": { "mm": 0.0 }, "default": { "mm": 5.0 } },
                { "name": "side", "help": "", "type": "choice", "choices": [{ "id": "left", "label": "Left" }],
                  "write": { "choice": "left" }, "default": null },
                { "name": "count", "help": "", "type": "int", "min": 0, "max": 3,
                  "write": { "int": 0 }, "default": null },
            ],
        }] })
    );
}

/// Every answer writes the JSON a caller reads.
#[test]
fn every_answer_writes_the_json_a_caller_reads() {
    let (mut editor, note) = note_editor();
    let id = editor
        .edit(&msg("geo.add_note"), None, |tx| {
            tx.insert(
                &note,
                ParamValues::from([(pn("text"), Value::Text("hi".into()))]),
            )
        })
        .unwrap();
    let object: Object = editor.document().object(id).unwrap().clone();
    let cases: Vec<(ControlAnswer, Json)> = vec![
        (ControlAnswer::Done, json!({ "done": true })),
        (
            ControlAnswer::Commands(vec![CommandInfo {
                id: "geo.x".into(),
                label: "X".into(),
                params: ParamSchema::empty(),
                shortcut: Some("Mod+X".into()),
                can_run: false,
                reason: Some("No document is open.".into()),
                job: true,
            }]),
            json!({ "commands": [{
                "id": "geo.x", "label": "X", "params": [], "shortcut": "Mod+X",
                "can_run": false, "reason": "No document is open.", "job": true,
            }] }),
        ),
        (
            ControlAnswer::Ran(CommandRan {
                undo: Some("Add".into()),
                changes: ObjectChanges {
                    added: vec![oid(3)],
                    changed: vec![oid(1)],
                    removed: vec![oid(2)],
                },
                status: "ok".into(),
                job: Some(4),
            }),
            json!({ "undo": "Add", "changes": { "added": [3], "changed": [1], "removed": [2] }, "status": "ok", "job": 4 }),
        ),
        (
            ControlAnswer::Ran(CommandRan {
                undo: None,
                changes: ObjectChanges::default(),
                status: String::new(),
                job: None,
            }),
            json!({ "undo": null, "changes": { "added": [], "changed": [], "removed": [] }, "status": "", "job": null }),
        ),
        (ControlAnswer::Tools(vec![]), json!({ "tools": [] })),
        (
            ControlAnswer::Project(ProjectState {
                project: ProjectInfo {
                    name: "a".into(),
                    path: Some("dir/a.vulcan".into()),
                    modified: true,
                },
                objects: vec![object],
                selection: vec![id],
                status: "s".into(),
                shown: [(oid(5), oid(6))].into(),
                tools: [oid(5)].into(),
                templates: [oid(6)].into(),
                attached: [(oid(5), oid(6))].into(),
                crashed: vec![CrashedProject {
                    id: "slot-1".into(),
                    project: "b".into(),
                    time_ms: 7,
                }],
                problems: vec![Problem {
                    text: msg("geo.wrong").with_arg(pn("size"), Value::mm(2.0)),
                    model: Some(oid(5)),
                    step: None,
                    fixes: Vec::new(),
                }],
                texts: Texts::default(),
            }),
            json!({
                "project": { "name": "a", "path": "dir/a.vulcan", "modified": true },
                "objects": [{ "id": id.raw(), "kind": "geo.note", "values": { "text": { "text": "hi" } } }],
                "selection": [id.raw()],
                "status": "s",
                "shown": [{ "model": 5, "step": 6 }],
                "templates": [6],
                "crashed": [{ "id": "slot-1", "project": "b", "time_ms": 7 }],
                "problems": [{
                    "text": { "key": "geo.wrong", "args": { "size": { "mm": 2.0 } } },
                    "model": 5,
                    "step": null,
                    "fixes": [],
                }],
            }),
        ),
        (
            ControlAnswer::Jobs(
                vec![JobInfo {
                    id: JobId::from_raw(2),
                    command: CommandId::parse("geo.x").unwrap(),
                    label: msg("geo.work"),
                    progress: 0.5,
                    parts: vec![JobPart {
                        name: "a".into(),
                        progress: 0.5,
                        error: None,
                    }],
                    state: JobState::Failed(msg("geo.wrong")),
                    said: Vec::new(),
                }],
                Texts::default(),
            ),
            json!({ "jobs": [{
                "job": 2, "command": "geo.x", "label": { "key": "geo.work", "args": {} },
                "progress": 0.5, "parts": [{ "name": "a", "progress": 0.5, "error": null }],
                "state": { "failed": { "key": "geo.wrong", "args": {} } },
                "said": [],
            }] }),
        ),
        (
            ControlAnswer::History(
                vec![
                    HistoryRow::Entry {
                        id: EntryId::from_raw(1),
                        label: msg("geo.add_note"),
                        time_ms: 9,
                        place: RowPlace::Current,
                    },
                    HistoryRow::SideBranch {
                        first: EntryId::from_raw(2).unwrap(),
                        count: 3,
                        open: true,
                    },
                ],
                Texts::default(),
            ),
            json!({ "rows": [
                { "entry": { "id": 1, "label": { "key": "geo.add_note", "args": {} }, "time_ms": 9, "place": "current" } },
                { "side_branch": { "first": 2, "count": 3, "open": true } },
            ] }),
        ),
        (
            ControlAnswer::Result(ResultInfo {
                size_mm: Some([1.0, 2.0, 3.0]),
                triangles: 12,
                facts: "f".into(),
                time_ms: Some(1.5),
                warnings: vec![msg("geo.warn")],
                error: None,
                up_to_date: true,
                places: vec![PlaceFound {
                    item: 2,
                    state: AnchorState::Moved { by_mm: 0.5 },
                    to: None,
                }],
                texts: Texts::default(),
            }),
            json!({
                "size_mm": [1.0, 2.0, 3.0], "triangles": 12, "facts": "f", "time_ms": 1.5,
                "warnings": [{ "key": "geo.warn", "args": {} }], "error": null, "up_to_date": true,
                "places": [{ "item": 2, "state": { "moved": { "by_mm": 0.5 } }, "to": null }],
            }),
        ),
        (
            ControlAnswer::Controls(vec![ControlInfo {
                name: "File".into(),
                kind: "menu".into(),
                rect: [1.0, 2.0, 3.0, 4.0],
                enabled: true,
                checked: Some(false),
            }]),
            json!({ "controls": [{ "name": "File", "kind": "menu", "rect": [1.0, 2.0, 3.0, 4.0], "enabled": true, "checked": false }] }),
        ),
        (
            ControlAnswer::Found(FoundPlace {
                at: Some([1.0, 2.0]),
                state: FoundState::Visible,
            }),
            json!({ "at": [1.0, 2.0], "state": "visible" }),
        ),
        (
            ControlAnswer::Found(FoundPlace {
                at: None,
                state: FoundState::Hidden,
            }),
            json!({ "at": null, "state": "hidden" }),
        ),
        (
            ControlAnswer::Found(FoundPlace {
                at: Some([0.0, 0.0]),
                state: FoundState::Covered,
            }),
            json!({ "at": [0.0, 0.0], "state": "covered" }),
        ),
        (
            ControlAnswer::Found(FoundPlace {
                at: None,
                state: FoundState::Outside,
            }),
            json!({ "at": null, "state": "outside" }),
        ),
        (
            ControlAnswer::Picture(Picture {
                width: 2,
                height: 3,
                png: vec![1, 2, 3],
            }),
            json!({ "width": 2, "height": 3 }),
        ),
        (
            ControlAnswer::Waited { reached: false },
            json!({ "reached": false }),
        ),
    ];
    for (answer, expected) in cases {
        assert_eq!(answer.to_json(), expected, "{answer:?}");
    }
}
