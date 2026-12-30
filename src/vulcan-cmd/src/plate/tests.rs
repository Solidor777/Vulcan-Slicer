// SPDX-License-Identifier: AGPL-3.0-only

use std::time::{Duration, Instant};

use vulcan_graph::{ParamName, Value};
use vulcan_profile::{Kind, Library, Profile};
use vulcan_resin::print::{LayerFile, Picture, PrintFile, pack, picture_sizes, write_print};
use vulcan_resin::raster::{Rings, draw};

use super::{changes, left_out, left_out_of, machine, picked_resin, print_settings};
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

#[test]
fn what_a_file_cannot_hold_is_counted() {
    let mut bench = Bench::new("left-out");
    let mut resin = Profile::new(Kind::Resin, "Two stages");
    for (setting, value) in [
        ("bottom_lift_2", 3.0),
        ("bottom_lift_2_speed", 1.5),
        ("bottom_return_2_speed", 2.0),
        ("normal_lift_2", 3.0),
        ("normal_lift_2_speed", 1.5),
        ("normal_return_2_speed", 2.0),
        ("bottom_rest_before_exposure", 1.0),
        ("bottom_rest_before_lift", 1.0),
        ("normal_rest_after_lift", 1.0),
    ] {
        let setting = ParamName::new(setting).unwrap();
        let Value::Number { unit, .. } = resin.values[&setting] else {
            panic!("{} is a number", setting.as_str());
        };
        resin.set(&setting, Value::Number { value, unit }).unwrap();
    }
    lock(&bench.library).save(resin.clone()).unwrap();
    bench.pick_resin("Two stages");

    for (name, expected) in [
        (
            "Elegoo Saturn",
            &[
                "bottom_lift_2",
                "bottom_lift_2_speed",
                "bottom_return_2_speed",
                "bottom_rest_before_lift",
                "normal_lift_2",
                "normal_lift_2_speed",
                "normal_return_2_speed",
                "normal_rest_after_lift",
            ][..],
        ),
        ("Photon P1 Max", &[]),
    ] {
        let plate = Value::Ref(Some(bench.plate()));
        let given = [("plate", plate), ("name", Value::Text(name.to_owned()))];
        bench.run("plate.set_machine", &given);
        let document = bench.engine.session().editor().document();
        let used = left_out(document, bench.plate());
        let names: Vec<&str> = used.iter().map(ParamName::as_str).collect();
        assert_eq!(names, expected, "{name}");
        let machine = lock(&bench.library)
            .get(Kind::Machine, name)
            .cloned()
            .unwrap();
        assert_eq!(left_out_of(&machine, &resin), used, "{name}");
    }
}

#[test]
fn a_layer_for_the_sl1_is_as_prusa_states_the_screen() {
    let mut bench = Bench::new("sl1-screen");
    bench.resin("My grey", 2.4, 30.0);
    bench.pick_resin("My grey");
    let plate = bench.plate();
    let on = [
        ("plate", Value::Ref(Some(plate))),
        ("name", Value::Text("Prusa SL1".to_owned())),
    ];
    bench.run("plate.set_machine", &on);
    let settings = print_settings(bench.engine.session().editor().document(), plate).unwrap();
    // A mark 20 mm along the plate's width and 5 mm along its depth at the front left.
    let points = [[0.0, 0.0], [20.0, 0.0], [20.0, 5.0], [0.0, 5.0]].map(glam::Vec2::from);
    let mark = Rings {
        points: &points,
        ring_ends: &[4],
    };
    let drawn = draw(&[mark], &settings.screen, &settings.edges);

    let target = bench.folder.join("corner.sl1");
    let mut file = LayerFile::create(&bench.folder.join("layers.zip")).unwrap();
    file.add(pack(0, &drawn, &settings.screen, &settings.file))
        .unwrap();
    let previews: Vec<Picture> = picture_sizes(&settings.file)
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![255; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    let layers = file.finish().unwrap();
    write_print(&target, &settings, &layers, &previews, &mut |_| true).unwrap();

    // The layers are the first PNG pictures of the file and are stored as they are, so the first
    // header holds the width and height of the first layer.
    let bytes = std::fs::read(&target).unwrap();
    let header = bytes.windows(4).position(|four| four == b"IHDR").unwrap();
    let side = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!([side(header + 4), side(header + 8)], [1440, 2560]);

    let mut read = PrintFile::open(&target).unwrap();
    assert_eq!(read.settings().screen.pixels, [2560, 1440]);
    assert_eq!(read.settings().screen.size_mm, [120.96, 68.04]);
    assert_eq!(read.layer(0).unwrap(), drawn);
}
