// SPDX-License-Identifier: AGPL-3.0-only
use std::path::Path;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::CommandId;
use vulcan_cmd::control::ControlRequest;
use vulcan_graph::{ObjectId, Value, built_in_name, scene};

use crate::dock::Workspace;
use crate::fixtures::{PanelBench, ScratchDir, scratch_dir};
use crate::properties::PropertiesView;
use crate::{AppDirs, ShellApp, ShellConfig};

/// A panel showing the settings of a step of the kind `kind` of an imported model, which the
/// command `command` adds with the settings `more`.
fn shown_step(command: &str, kind: &str, more: (&str, Value)) -> (PanelBench, ObjectId) {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    let model = bench.import();
    bench.run(command, &[("model", Value::Ref(Some(model))), more]);
    let document = bench.engine().session().editor().document();
    let step = scene::steps_of(document, model)
        .into_iter()
        .find(|&step| document.object(step).unwrap().kind().to_string() == kind)
        .expect("the step was added");
    let settings = [
        ("objects", Value::RefList(vec![model])),
        ("step", Value::Ref(Some(step))),
    ];
    bench.run("select.set", &settings);
    bench.wait_for_steps();
    (bench, step)
}

fn entries(bench: &PanelBench) -> usize {
    let history = bench.engine().session().editor().history();
    history.entries().count()
}

fn shows(bench: &PanelBench, name: &str) -> bool {
    bench
        .harness
        .query_all_by_label_contains(name)
        .next()
        .is_some()
}

#[test]
fn a_skin_shows_only_what_its_pattern_uses() {
    let kind = ("kind", Value::Text("step.skin".to_owned()));
    let (mut bench, step) = shown_step("step.add", scene::SKIN, kind);
    assert!(shows(&bench, "Point distance") && shows(&bench, "Seed"));
    assert!(!shows(&bench, "Wavelength") && !shows(&bench, "Kept"));

    let settings = [
        ("step", Value::Ref(Some(step))),
        ("name", Value::Text("pattern".to_owned())),
        ("value", Value::Choice("ripple".to_owned())),
    ];
    bench.run("step.set", &settings);
    bench.draw();
    assert!(shows(&bench, "Wavelength"));
    assert!(!shows(&bench, "Point distance") && !shows(&bench, "Seed"));
}

#[test]
fn a_hole_is_edited_in_its_row() {
    // The place on the face of the imported model that lies on the plate.
    let spot = Value::Spot {
        at: glam::DVec3::new(2.0, 2.0, 0.0),
        facing: -glam::DVec3::Z,
        origin: 0,
    };
    let (mut bench, step) = shown_step("shape.add_hole", scene::HOLES, ("spot", spot));
    let count = entries(&bench);
    bench
        .harness
        .get_by_role_and_label(egui::accesskit::Role::SpinButton, "Width of hole 1")
        .click();
    bench.draw();
    bench
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    bench.harness.event(egui::Event::Text("4".to_owned()));
    bench.harness.key_press(egui::Key::Enter);
    bench.draw();
    bench.wait_for_steps();

    let document = bench.engine().session().editor().document();
    let holes = document
        .object(step)
        .unwrap()
        .value(&built_in_name("holes"));
    let Some(Value::Items(holes)) = holes else {
        panic!("{holes:?}");
    };
    assert_eq!(holes[0].values[&built_in_name("width")], Value::mm(4.0));
    assert_eq!(entries(&bench), count + 1);
}

/// Draws frames of the window until `done` says it shows what `what` names.
fn until(
    harness: &mut Harness<'_, ShellApp>,
    what: &str,
    done: impl Fn(&Harness<'_, ShellApp>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !done(harness) {
        assert!(Instant::now() < deadline, "{what} is not shown");
        std::thread::sleep(Duration::from_millis(5));
        harness.step();
    }
}

/// Chooses Subtract in the Add step menu of the selected model.
fn choose_subtract(harness: &mut Harness<'_, ShellApp>) {
    until(harness, "the steps of the model", |harness| {
        harness.query_by_label("Add step").is_some()
    });
    harness.get_by_label("Add step").click();
    until(harness, "the menu", |harness| {
        harness.query_by_label("Subtract").is_some()
    });
    harness.get_by_label("Subtract").click();
    harness.step();
    harness.step();
}

/// Imports a model file called `name` into the window, as a script does, and waits for its row.
fn import(harness: &mut Harness<'_, ShellApp>, folder: &Path, name: &str) {
    let path = folder.join(format!("{name}.stl"));
    let mut text = String::from("solid t\n");
    let corners = [[0, 0, 0], [10, 0, 0], [0, 10, 0], [0, 0, 10]];
    for triangle in [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]] {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for [x, y, z] in triangle.map(|corner: usize| corners[corner]) {
            text.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        text.push_str("endloop\nendfacet\n");
    }
    text.push_str("endsolid t\n");
    std::fs::write(&path, text).unwrap();
    let request = ControlRequest::RunCommand {
        command: CommandId::parse("file.import").unwrap(),
        params: [(built_in_name("paths"), Value::List(vec![Value::Path(path)]))]
            .into_iter()
            .collect(),
    };
    harness.state_mut().control().send(request, |reply| {
        reply.expect("the import is not refused");
    });
    until(harness, name, |harness| {
        harness.query_all_by_label(name).next().is_some()
    });
}

/// A fresh folder and the application window in it. The window comes second, so that it is
/// dropped, and lets go of its files, before the folder is removed.
fn window<'a>() -> (ScratchDir, Harness<'a, ShellApp>) {
    let folder = scratch_dir();
    let dirs = AppDirs {
        config: folder.join("config"),
        data: folder.join("data"),
    };
    let app = ShellApp::new(ShellConfig::new(dirs)).unwrap();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut ShellApp| {
                app.logic(ui.ctx());
                app.frame(ui);
            },
            app,
        );
    for _ in 0..4 {
        harness.step();
    }
    (folder, harness)
}

/// Runs a command in the window, as a script does.
fn send(harness: &mut Harness<'_, ShellApp>, command: &str, params: &[(&str, Value)]) {
    let request = ControlRequest::RunCommand {
        command: CommandId::parse(command).unwrap(),
        params: params
            .iter()
            .map(|(name, value)| (built_in_name(name), value.clone()))
            .collect(),
    };
    harness.state_mut().control().send(request, |reply| {
        reply.expect("the command is not refused");
    });
    harness.step();
}

#[test]
fn delete_takes_the_picked_hole_and_keeps_the_rest() {
    let (folder, mut harness) = window();
    import(&mut harness, &folder, "block");
    for x in [2.0, 5.0] {
        let spot = Value::Spot {
            at: glam::DVec3::new(x, 2.0, 0.0),
            facing: -glam::DVec3::Z,
            origin: 0,
        };
        // The one model of a fresh project is the selected one.
        send(&mut harness, "shape.add_hole", &[("spot", spot)]);
    }
    until(&mut harness, "the rows of both holes", |harness| {
        harness.query_by_label("Hole 2").is_some()
    });
    harness.get_by_label("Hole 1").click();
    harness.step();
    harness.step();

    harness.key_press(egui::Key::Delete);
    until(&mut harness, "the second hole alone", |harness| {
        harness.query_by_label("Hole 1").is_none() && harness.query_by_label("Hole 2").is_some()
    });
    // One step of undo brings the hole back.
    send(&mut harness, "edit.undo", &[]);
    until(&mut harness, "both holes again", |harness| {
        harness.query_by_label("Hole 1").is_some() && harness.query_by_label("Hole 2").is_some()
    });
}

#[test]
fn subtract_from_add_step_asks_for_the_other_model() {
    let (folder, mut harness) = window();
    import(&mut harness, &folder, "first");
    // With no other model there is nothing to ask for.
    choose_subtract(&mut harness);
    assert!(harness.query_by_label("OK").is_none());
    import(&mut harness, &folder, "second");

    choose_subtract(&mut harness);
    until(&mut harness, "the question", |harness| {
        harness
            .query_by_role_and_label(egui::accesskit::Role::ComboBox, "With")
            .is_some()
    });
    harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "With")
        .click();
    harness.step();
    harness.step();
    // The list of the question is drawn after the row of the model in Objects.
    harness
        .get_all_by_label("first")
        .last()
        .expect("the other model is offered")
        .click();
    harness.step();
    harness.get_by_label("OK").click();
    until(&mut harness, "the word of a tool", |harness| {
        harness.query_by_label("tool").is_some()
    });
}

#[test]
fn a_hole_row_in_support_goes_to_prepare_with_the_tool_on() {
    let (folder, mut harness) = window();
    import(&mut harness, &folder, "block");
    let spot = Value::Spot {
        at: glam::DVec3::new(2.0, 2.0, 0.0),
        facing: -glam::DVec3::Z,
        origin: 0,
    };
    send(&mut harness, "shape.add_hole", &[("spot", spot)]);
    until(&mut harness, "the row of the hole", |harness| {
        harness.query_by_label("Hole 1").is_some()
    });
    let session = harness.state().session();
    let model = session
        .selection()
        .primary()
        .expect("the model is selected");
    let document = session.editor().document();
    let step = scene::steps_of(document, model)
        .into_iter()
        .find(|&step| document.object(step).unwrap().kind().to_string() == scene::HOLES)
        .expect("the hole has its step");
    let support = Value::Choice("support".to_owned());
    send(&mut harness, "workspace.show", &[("workspace", support)]);
    let selected = [
        ("objects", Value::RefList(vec![model])),
        ("step", Value::Ref(Some(step))),
    ];
    send(&mut harness, "select.set", &selected);
    harness.step();
    harness.get_by_label("Settings").click();
    until(&mut harness, "the row of the hole", |harness| {
        harness.query_by_label("Hole 1").is_some()
    });
    harness.get_by_label("Hole 1").click();
    harness.step();
    harness.step();
    assert_eq!(harness.state().dock().workspace(), Workspace::Prepare);
    assert_eq!(harness.state().tool(), "drain_hole");
}

#[test]
fn the_second_half_of_a_cut_is_not_said_to_be_empty_plugs() {
    let spot = Value::Spot {
        at: glam::DVec3::new(2.0, 2.0, 0.0),
        facing: -glam::DVec3::Z,
        origin: 0,
    };
    let (mut bench, _) = shown_step("shape.add_hole", scene::HOLES, ("spot", spot));
    let model = bench.engine().session().selection().primary().unwrap();
    bench.run(
        "shape.cut",
        &[
            ("model", Value::Ref(Some(model))),
            ("at", Value::Point3(glam::DVec3::new(0.0, 0.0, 4.0))),
            ("normal", Value::Point3(glam::DVec3::Z)),
        ],
    );
    let document = bench.engine().session().editor().document();
    let kind = vulcan_graph::KindId::parse(scene::MODEL).unwrap();
    let half = document
        .objects_of_kind(&kind)
        .map(vulcan_graph::Object::id)
        .find(|&other| other != model)
        .expect("the cut made a second half");
    bench.run("select.set", &[("objects", Value::RefList(vec![half]))]);
    bench.wait_for_steps();
    assert!(!shows(&bench, "every plug in it"));
}
