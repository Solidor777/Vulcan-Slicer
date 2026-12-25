// SPDX-License-Identifier: AGPL-3.0-only

use std::time::{Duration, Instant};

use vulcan_graph::{ParamName, Value};
use vulcan_profile::Library;

use super::{changes, machine, picked_resin, print_settings};
use crate::JobState;
use crate::engine::Ran;
use crate::fixtures::cmd;
use crate::profiles::lock;
use crate::profiles::tests::Bench;

/// Runs a job command and pumps until it has ended well.
fn finish(bench: &mut Bench, command: &str, settings: &[(&str, Value)]) {
    let Ran::Job(id) = bench.run(command, settings) else {
        panic!("{command} started no job");
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        bench.engine.pump();
        let job = bench.engine.jobs().iter().find(|job| job.id == id).unwrap();
        if job.state != JobState::Running {
            assert_eq!(job.state, JobState::Done);
            return;
        }
        assert!(Instant::now() < deadline, "the job did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn choosing_another_resin_drops_the_changes_and_one_undo_brings_both_back() {
    let mut bench = Bench::new("another-resin");
    bench.resin("My grey", 2.4, 30.0);
    bench.resin("Water clear", 3.0, 40.0);
    bench.pick_resin("My grey");
    bench.change("exposure", 2.6);
    bench.change("bottom_exposure", 32.0);

    bench.pick_resin("Water clear");

    assert_eq!(bench.used("exposure"), 3.0);
    let session = bench.engine.session();
    let said: Vec<String> = session
        .said()
        .iter()
        .map(|message| session.registry().text(message))
        .collect();
    assert_eq!(said, ["2 changes to My grey were dropped."]);
    bench.run("edit.undo", &[]);
    let document = bench.engine.session().editor().document();
    assert_eq!(
        picked_resin(document, bench.plate()).unwrap().name,
        "My grey"
    );
    assert_eq!(changes(document, bench.plate()).len(), 2);
    assert_eq!(bench.used("exposure"), 2.6);
    assert_eq!(bench.used("bottom_exposure"), 32.0);
}

#[test]
fn a_project_keeps_its_values_without_the_profiles() {
    let mut bench = Bench::new("keeps-values");
    bench.resin("My grey", 2.4, 30.0);
    bench.pick_resin("My grey");
    bench.change("exposure", 2.6);
    let path = bench.folder.join("project.vulcan");
    finish(
        &mut bench,
        "file.save_as",
        &[("path", Value::Path(path.clone()))],
    );
    let plate = bench.plate();
    let before = bench.engine.session().editor().document();
    let settings = print_settings(before, plate).unwrap();
    let held = machine(before, plate).unwrap();

    *lock(&bench.library) = Library::open(&bench.folder.join("none"));
    let discard = ("discard", Value::Bool(true));
    bench.run("file.new", std::slice::from_ref(&discard));
    finish(
        &mut bench,
        "file.open",
        &[("path", Value::Path(path)), discard],
    );

    let document = bench.engine.session().editor().document();
    let plate = bench.plate();
    assert_eq!(print_settings(document, plate).unwrap(), settings);
    assert_eq!(settings.exposure_s, 2.6);
    assert_eq!(settings.resin, "My grey");
    assert_eq!(machine(document, plate).unwrap(), held);
    assert_eq!(changes(document, plate).len(), 1);
}

#[test]
fn a_resin_put_where_the_machine_goes_is_refused() {
    let mut bench = Bench::new("wrong-kind");
    bench.resin("My grey", 2.4, 30.0);
    bench.pick_resin("My grey");
    let plate = bench.plate();
    let document = bench.engine.session().editor().document();
    let resin = picked_resin(document, plate).unwrap().to_text();

    let settings = [
        ("objects", Value::RefList(vec![plate])),
        ("name", Value::Text("machine".to_owned())),
        ("value", Value::Text(resin)),
    ]
    .into_iter()
    .map(|(name, value)| (ParamName::new(name).unwrap(), value))
    .collect();
    let refused = bench.engine.run(&cmd("object.set"), &settings, None);

    assert!(refused.is_err());
}
