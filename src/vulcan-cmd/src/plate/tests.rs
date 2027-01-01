// SPDX-License-Identifier: AGPL-3.0-only

use std::time::{Duration, Instant};

use vulcan_graph::scene::MODEL;
use vulcan_graph::{KindId, ParamName, Unit, Value};
use vulcan_profile::{Kind, Library, MachineValues, Profile, photon_p1_max};
use vulcan_resin::print::{
    Format, LayerFile, Picture, PrintFile, TimesWay, pack, picture_sizes, write_print,
};
use vulcan_resin::raster::{Rings, draw};

use super::{
    changes, file_kind, left_out, left_out_of, machine, missing, no_place_for, picked_resin,
    print_settings, shown, times_way, tried, ways, written,
};
use crate::engine::Ran;
use crate::fixtures::cmd;
use crate::profiles::lock;
use crate::profiles::tests::Bench;
use crate::{CommandError, JobState};

/// Runs a job command and pumps until it has ended well.
fn finish(bench: &mut Bench, command: &str, settings: &[(&str, Value)]) {
    let Ran::Job(id) = bench.run(command, settings) else {
        panic!("{command} started no job");
    };
    let deadline = Instant::now() + Duration::from_secs(300);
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
    let once = &settings.exposures;
    file.add(pack(&drawn, &[], once, &settings.screen, &settings.file))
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

#[test]
fn a_new_project_takes_the_printer_picked_last() {
    let mut bench = Bench::without_printer("picked-last");
    let plate = Value::Ref(Some(bench.plate()));
    let name = Value::Text("Elegoo Saturn".to_owned());
    bench.run("plate.set_machine", &[("plate", plate), ("name", name)]);

    bench.run("file.new", &[("discard", Value::Bool(true))]);

    let document = bench.engine.session().editor().document();
    let held = machine(document, bench.plate()).expect("the new plate has a machine");
    assert_eq!(held.name, "Elegoo Saturn");
}

/// Imports a solid of four faces.
fn import_solid(bench: &mut Bench) {
    let path = bench.folder.join("solid.stl");
    let mut text = String::from("solid t\n");
    for triangle in [
        ["0 0 0", "0 10 0", "10 0 0"],
        ["0 0 0", "10 0 0", "0 0 10"],
        ["0 0 0", "0 0 10", "0 10 0"],
        ["10 0 0", "0 10 0", "0 0 10"],
    ] {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for corner in triangle {
            text.push_str(&format!("vertex {corner}\n"));
        }
        text.push_str("endloop\nendfacet\n");
    }
    text.push_str("endsolid t\n");
    std::fs::write(&path, text).unwrap();
    let paths = Value::List(vec![Value::Path(path)]);
    finish(bench, "file.import", &[("paths", paths)]);
    // The model has no box until its shape is worked out.
    while !bench.engine.is_settled() {
        bench.engine.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_support_time_is_left_out_of_a_one_time_file() {
    let mut bench = Bench::new("support-time");
    bench.resin("My grey", 2.0, 30.0);
    bench.pick_resin("My grey");
    let plate = bench.plate();
    let document = bench.engine.session().editor().document();
    let step = super::slice_step(document, plate).unwrap().id();
    let time = Value::Number {
        value: 3.0,
        unit: Unit::Second,
    };
    let setting = Value::Text("support_exposure".to_owned());
    let step = Value::Ref(Some(step));
    bench.run(
        "step.set",
        &[("step", step), ("name", setting), ("value", time)],
    );
    let support_exposure = ParamName::new("support_exposure").unwrap();

    for (printer, way, left) in [
        ("Elegoo Saturn 3", TimesWay::One, true),
        ("Elegoo Mars", TimesWay::Again, false),
        (photon_p1_max().name.as_str(), TimesWay::Second, false),
    ] {
        let printer = Value::Text(printer.to_owned());
        let on = Value::Ref(Some(plate));
        bench.run("plate.set_machine", &[("plate", on), ("name", printer)]);

        let document = bench.engine.session().editor().document();
        let settings = print_settings(document, plate).unwrap();
        assert_eq!(settings.exposures.way, way);
        assert_eq!(settings.support_exposure_s, Some(3.0));
        let names = left_out(document, plate);
        assert_eq!(names.contains(&support_exposure), left, "{way:?}");
    }

    // A choice that the form of the files cannot hold gives one time.
    let mut goo = lock(&bench.library)
        .get(Kind::Machine, "Elegoo Saturn 3")
        .cloned()
        .unwrap();
    let choice = ParamName::new("times_in_layer").unwrap();
    goo.set(&choice, Value::Choice("second".to_owned()))
        .unwrap();
    assert_eq!(times_way(&goo), TimesWay::One);
    assert_eq!(ways(&goo), [TimesWay::One, TimesWay::Again, TimesWay::Grey]);
}

#[test]
fn slicing_without_a_printer_is_refused() {
    let mut bench = Bench::without_printer("no-printer");
    import_solid(&mut bench);

    let refused = bench
        .engine
        .run(&cmd("slice.run"), &Default::default(), None);

    let Err(CommandError::Failed(why)) = refused else {
        panic!("the slice was not refused");
    };
    let said = bench.engine.session().registry().text(&why);
    assert_eq!(said, "Choose a printer first.");
}

#[test]
fn a_new_machine_holds_no_numbers_of_another_and_is_not_tried() {
    let mut bench = Bench::new("new-machine");
    let mine = [
        ("kind", Value::Choice("machine".to_owned())),
        ("name", Value::Text("Mine".to_owned())),
    ];
    bench.run("profile.new", &mine);
    let mine = || {
        lock(&bench.library)
            .get(Kind::Machine, "Mine")
            .cloned()
            .unwrap()
    };

    let asked: Vec<&str> = mine()
        .missing()
        .iter()
        .map(|field| field.def.name.as_str())
        .collect();
    assert_eq!(
        asked,
        [
            "print_name",
            "size",
            "pixels_x",
            "pixels_y",
            "file_type",
            "file_ending"
        ]
    );
    let mut ended = mine();
    let kind = ParamName::new("file_type").unwrap();
    ended.set(&kind, Value::Choice("pwsz".to_owned())).unwrap();
    let ending = ParamName::new("file_ending").unwrap();
    ended.set(&ending, Value::Text("pp1m".to_owned())).unwrap();
    assert!(!tried(&ended));
}

#[test]
fn a_resin_for_the_sl1_is_complete_without_lifts() {
    let bench = Bench::new("sl1-complete");
    let sl1 = lock(&bench.library)
        .get(Kind::Machine, "Prusa SL1")
        .cloned();
    let mut resin = Profile::new(Kind::Resin, "No lifts");
    for (setting, value) in [
        ("layer_height", 0.05),
        ("exposure", 2.0),
        ("bottom_exposure", 30.0),
    ] {
        let setting = ParamName::new(setting).unwrap();
        let Value::Number { unit, .. } = resin.values[&setting] else {
            panic!("{} is a number", setting.as_str());
        };
        resin.set(&setting, Value::Number { value, unit }).unwrap();
    }

    let asked = missing(sl1.as_ref(), &resin);

    let asked: Vec<&str> = asked.iter().map(|field| field.def.name.as_str()).collect();
    assert_eq!(asked, Vec::<&str>::new());
}

#[test]
fn the_first_printer_takes_the_models_to_the_middle_of_its_plate() {
    let mut bench = Bench::without_printer("first-printer");
    import_solid(&mut bench);
    let kind = KindId::parse(MODEL).unwrap();
    let document = bench.engine.session().editor().document();
    let model = document.objects_of_kind(&kind).next().unwrap().id();
    let middle = |bench: &mut Bench| {
        let deadline = Instant::now() + Duration::from_secs(300);
        while !bench.engine.is_settled() {
            assert!(Instant::now() < deadline, "the models did not settle");
            bench.engine.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        let centre = bench.engine.world_box(model).unwrap().centre();
        [centre.x, centre.y]
    };
    let before = middle(&mut bench);

    let plate = Value::Ref(Some(bench.plate()));
    let name = Value::Text("Elegoo Saturn".to_owned());
    bench.run("plate.set_machine", &[("plate", plate), ("name", name)]);

    // The plate of the printer is 192 by 120 mm.
    assert_eq!(middle(&mut bench), [96.0, 60.0]);
    bench.run("edit.undo", &[]);
    assert_eq!(middle(&mut bench), before);
    let document = bench.engine.session().editor().document();
    assert!(machine(document, bench.plate()).is_none());
}

#[test]
fn a_printer_with_two_lift_stages_asks_for_the_speed_of_the_second() {
    let bench = Bench::new("second-lift");
    let machine = |name: &str| lock(&bench.library).get(Kind::Machine, name).cloned();
    let mut resin = Profile::new(Kind::Resin, "Half a lift");
    let setting = ParamName::new("normal_lift_2").unwrap();
    resin.set(&setting, Value::mm(3.0)).unwrap();

    for (printer, asks) in [("Elegoo Saturn 3", true), ("Elegoo Saturn", false)] {
        let asked = missing(machine(printer).as_ref(), &resin);

        let asked: Vec<&str> = asked.iter().map(|field| field.def.name.as_str()).collect();
        for speed in ["normal_lift_2_speed", "normal_return_2_speed"] {
            assert_eq!(asked.contains(&speed), asks, "{printer} {speed}: {asked:?}");
        }
    }
}

/// A machine of one's own, copied from the Elegoo Saturn, that the plate uses.
fn use_own_machine(bench: &mut Bench) {
    let text = |text: &str| Value::Text(text.to_owned());
    let kind = ("kind", Value::Choice("machine".to_owned()));
    let from = ("from", text("Elegoo Saturn"));
    bench.run("profile.new", &[kind, ("name", text("Mine")), from]);
    let plate = Value::Ref(Some(bench.plate()));
    bench.run(
        "plate.set_machine",
        &[("plate", plate), ("name", text("Mine"))],
    );
}

/// Saves `values` as settings of the machine called `machine`.
fn save_machine(bench: &mut Bench, machine: &str, values: &str) {
    let settings = [
        ("kind", Value::Choice("machine".to_owned())),
        ("name", Value::Text(machine.to_owned())),
        ("values", Value::Text(values.to_owned())),
    ];
    bench.run("profile.set", &settings);
}

/// The name of the machine of a new project.
fn of_new_project(bench: &mut Bench) -> Option<String> {
    bench.run("file.new", &[("discard", Value::Bool(true))]);
    let document = bench.engine.session().editor().document();
    machine(document, bench.plate()).map(|machine| machine.name)
}

#[test]
fn a_new_project_takes_no_printer_that_lacks_a_setting() {
    let mut bench = Bench::new("kept-incomplete");
    use_own_machine(&mut bench);

    save_machine(&mut bench, "Mine", r#"{"pixels_x": 0}"#);

    assert_eq!(of_new_project(&mut bench), None);
}

#[test]
fn a_new_project_takes_the_copy_that_a_built_in_printer_was_saved_as() {
    let mut bench = Bench::new("kept-copy");

    save_machine(&mut bench, "Photon P1 Max", r#"{"mirrored": false}"#);

    let kept = of_new_project(&mut bench);
    assert_eq!(kept.as_deref(), Some("My Photon P1 Max"));
    let settings = [
        ("kind", Value::Choice("machine".to_owned())),
        ("name", Value::Text("Shop".to_owned())),
        ("plate", Value::Ref(Some(bench.plate()))),
    ];
    bench.run("profile.save_from_project", &settings);
    assert_eq!(of_new_project(&mut bench).as_deref(), Some("Shop"));
}

#[test]
fn saving_a_printer_in_use_incomplete_says_that_the_plate_keeps_its_values() {
    let mut bench = Bench::new("plate-keeps");
    use_own_machine(&mut bench);

    save_machine(&mut bench, "Mine", r#"{"file_type": ""}"#);

    let session = bench.engine.session();
    let said: Vec<String> = session
        .said()
        .iter()
        .map(|message| session.registry().text(message))
        .collect();
    assert_eq!(
        said,
        ["Mine has no print file type, so the plate keeps the earlier values."]
    );
}

#[test]
fn a_new_project_keeps_the_resin() {
    let mut bench = Bench::new("new-project");
    let name = Value::Text("Grey".to_owned());
    bench.run("profile.new_from_start", &[("name", name)]);

    bench.run("file.new", &[("discard", Value::Bool(true))]);

    let document = bench.engine.session().editor().document();
    assert_eq!(picked_resin(document, bench.plate()).unwrap().name, "Grey");
}

#[test]
fn a_new_project_takes_no_resin_of_another_printer() {
    let mut bench = Bench::new("other-printer");
    let name = Value::Text("Grey".to_owned());
    bench.run("profile.new_from_start", &[("name", name)]);
    let plate = Value::Ref(Some(bench.plate()));
    let printer = Value::Text("Elegoo Saturn".to_owned());
    bench.run("plate.set_machine", &[("plate", plate), ("name", printer)]);

    bench.run("file.new", &[("discard", Value::Bool(true))]);

    let document = bench.engine.session().editor().document();
    assert!(picked_resin(document, bench.plate()).is_none());
}

/// The settings of a resin that the files of the printer called `name` have no place for, in the
/// order of the resin's settings.
fn unheld(bench: &Bench, name: &str) -> Vec<String> {
    let library = lock(&bench.library);
    let machine = library.get(Kind::Machine, name).unwrap();
    (vulcan_profile::fields(Kind::Resin).iter())
        .map(|field| field.def.name.as_str())
        .filter(|setting| no_place_for(machine, setting))
        .map(str::to_owned)
        .collect()
}

/// The movement settings of both kinds of layer that end in one of `ends`.
fn of_layers(ends: &[&str]) -> Vec<String> {
    (["bottom", "normal"].iter())
        .flat_map(|layers| ends.iter().map(move |end| format!("{layers}_{end}")))
        .collect()
}

#[test]
fn a_printer_has_no_place_for_the_settings_its_files_cannot_hold() {
    let bench = Bench::new("unheld");
    let light = ["light_power", "bottom_light_power"].map(str::to_owned);
    // Only the Anycubic ZIP files state these two.
    let vat = ["vat_temperature", "film"].map(str::to_owned);
    let stage = ["lift_2", "lift_2_speed", "return_2_speed"];
    let round = ["rest_before_lift", "rest_after_lift"];
    let half = "half_grey".to_owned();
    let movement = [
        "lift_1",
        "lift_1_speed",
        "lift_2",
        "lift_2_speed",
        "return_1_speed",
        "return_2_speed",
        "rest_before_exposure",
        "rest_before_lift",
        "rest_after_lift",
    ];
    let expect = |names: &[&[String]]| {
        let mut all = names.concat();
        all.sort();
        all
    };
    for (printer, expected) in [
        (
            "Photon P1 Max",
            expect(&[&light, std::slice::from_ref(&half)]),
        ),
        (
            "Elegoo Saturn",
            expect(&[
                &vat,
                &of_layers(&stage),
                &of_layers(&round),
                &["bottom_return_1_speed".to_owned(), half.clone()],
            ]),
        ),
        (
            "Anycubic Photon Mono",
            expect(&[
                &vat,
                &light,
                &of_layers(&round),
                &["bottom_rest_before_exposure".to_owned(), half.clone()],
            ]),
        ),
        (
            "Prusa SL1",
            expect(&[
                &vat,
                &light,
                &of_layers(&movement),
                &["bottom_layers".to_owned(), half.clone()],
            ]),
        ),
        (
            "Elegoo Saturn 3",
            expect(&[&vat, std::slice::from_ref(&half)]),
        ),
    ] {
        let mut found = unheld(&bench, printer);
        found.sort();
        assert_eq!(found, expected, "{printer}");
    }
}

#[test]
fn half_time_grey_has_a_place_where_parts_get_their_times_by_grey() {
    let mut own = photon_p1_max();
    assert!(no_place_for(&own, "half_grey"));
    let way = ParamName::new("times_in_layer").unwrap();
    own.set(&way, Value::Choice("grey".to_owned())).unwrap();
    assert!(!no_place_for(&own, "half_grey"));
    assert!(!no_place_for(&own, "support_exposure"));
}

#[test]
fn a_hidden_needed_setting_is_not_missing() {
    let bench = Bench::new("hidden-needed");
    let saturn = lock(&bench.library)
        .get(Kind::Machine, "Elegoo Saturn")
        .cloned();
    let resin = Profile::new(Kind::Resin, "Empty");

    let asked = missing(saturn.as_ref(), &resin);

    let asked: Vec<&str> = asked.iter().map(|field| field.def.name.as_str()).collect();
    assert!(!asked.contains(&"bottom_return_1_speed"), "{asked:?}");
    assert!(asked.contains(&"normal_return_1_speed"), "{asked:?}");
}

#[test]
fn a_resin_copied_to_a_printer_with_one_lift_stage_holds_the_joined_values() {
    let mut bench = Bench::new("joined-copy");
    bench.resin("Two stages", 2.4, 30.0);
    let values = r#"{"normal_lift_1": 3.0, "normal_lift_1_speed": 2.0, "normal_lift_2": 4.0,
        "normal_lift_2_speed": 3.0, "normal_return_2_speed": 1.5}"#
        .to_owned();
    let settings = [
        ("kind", Value::Choice("resin".to_owned())),
        ("name", Value::Text("Two stages".to_owned())),
        ("values", Value::Text(values)),
    ];
    bench.run("profile.set", &settings);
    let settings = [
        ("kind", Value::Choice("resin".to_owned())),
        ("name", Value::Text("Two stages".to_owned())),
        ("machine", Value::Text("Elegoo Saturn".to_owned())),
        ("to", Value::Text("Joined".to_owned())),
    ];

    bench.run("profile.copy_to", &settings);

    let copy = lock(&bench.library)
        .get(Kind::Resin, "Joined")
        .cloned()
        .unwrap();
    let held = |setting: &str| {
        let name = ParamName::new(setting).unwrap();
        let Value::Number { value, .. } = copy.values[&name] else {
            panic!("{setting} is a number");
        };
        (value, copy.to_check.contains(&name))
    };
    assert_eq!(held("normal_lift_1"), (7.0, true));
    assert_eq!(held("normal_lift_1_speed"), (2.0, true));
    for hidden in [
        "normal_lift_2",
        "normal_lift_2_speed",
        "normal_return_2_speed",
    ] {
        assert_eq!(held(hidden).0, 0.0, "{hidden}");
    }
}

#[test]
fn a_hidden_value_shows_as_long_as_it_takes_part_in_what_is_written() {
    let mut bench = Bench::new("takes-part");
    let text = |text: &str| Value::Text(text.to_owned());
    let resin = || Value::Choice("resin".to_owned());
    let plate = Value::Ref(Some(bench.plate()));
    let on_saturn = [("plate", plate.clone()), ("name", text("Elegoo Saturn"))];
    bench.run("plate.set_machine", &on_saturn);
    bench.run("profile.new", &[("kind", resin()), ("name", text("Old"))]);
    let hidden = ParamName::new("bottom_return_1_speed").unwrap();
    // The plate holds the values of the resin as it is saved, and the file takes the slower one.
    for (bottom, normal, takes_part) in [(1.667, 2.5, true), (1.667, 3.0, true), (3.0, 3.0, false)]
    {
        let values =
            format!(r#"{{"bottom_return_1_speed": {bottom}, "normal_return_1_speed": {normal}}}"#);
        let values = [
            ("kind", resin()),
            ("name", text("Old")),
            ("values", text(&values)),
        ];
        bench.run("profile.set", &values);
        bench.run(
            "plate.set_resin",
            &[("plate", plate.clone()), ("name", text("Old"))],
        );
        let document = bench.engine.session().editor().document();
        let machine = machine(document, bench.plate()).unwrap();
        let named = left_out(document, bench.plate());

        assert_eq!(
            shown(&machine, hidden.as_str(), &named),
            takes_part,
            "{bottom} {normal}"
        );
        let stated = written(document, bench.plate());
        let normal_speed = ParamName::new("normal_return_1_speed").unwrap();
        let Some((_, Value::Number { value, .. })) =
            stated.iter().find(|(name, _)| *name == normal_speed)
        else {
            panic!("the file states a return speed");
        };
        assert_eq!(*value, f64::min(bottom, normal));
    }
}

#[test]
fn a_copy_for_a_printer_that_lights_again_keeps_the_rests_round_the_lift() {
    let mut bench = Bench::new("rests-again");
    bench.resin("Rests", 2.4, 30.0);
    let values = r#"{"bottom_rest_before_lift": 1.0, "normal_rest_after_lift": 2.0}"#;
    let settings = [
        ("kind", Value::Choice("resin".to_owned())),
        ("name", Value::Text("Rests".to_owned())),
        ("values", Value::Text(values.to_owned())),
    ];
    bench.run("profile.set", &settings);
    let settings = [
        ("kind", Value::Choice("resin".to_owned())),
        ("name", Value::Text("Rests".to_owned())),
        ("machine", Value::Text("Elegoo Saturn".to_owned())),
        ("to", Value::Text("Copy".to_owned())),
    ];

    bench.run("profile.copy_to", &settings);

    let library = lock(&bench.library);
    let copy = library.get(Kind::Resin, "Copy").unwrap();
    let saturn = library.get(Kind::Machine, "Elegoo Saturn").unwrap();
    for (setting, seconds) in [
        ("bottom_rest_before_lift", 1.0),
        ("normal_rest_after_lift", 2.0),
    ] {
        let name = ParamName::new(setting).unwrap();
        assert!(
            matches!(copy.values[&name], Value::Number { value, .. } if value == seconds),
            "{setting}"
        );
        assert!(shown(saturn, setting, &[]), "{setting}");
    }
}

#[test]
fn start_values_for_the_sl1_name_nothing_as_left_out() {
    let mut bench = Bench::new("sl1-start");
    let plate = Value::Ref(Some(bench.plate()));
    let printer = Value::Text("Prusa SL1".to_owned());
    bench.run("plate.set_machine", &[("plate", plate), ("name", printer)]);

    bench.run(
        "profile.new_from_start",
        &[("name", Value::Text("Grey".to_owned()))],
    );

    let document = bench.engine.session().editor().document();
    assert_eq!(left_out(document, bench.plate()), Vec::<ParamName>::new());
    let resin = picked_resin(document, bench.plate()).unwrap();
    let layers = ParamName::new("bottom_layers").unwrap();
    assert_eq!(resin.values[&layers], Value::Int(1));
}

#[test]
fn a_printer_of_ones_own_writes_crealitys_files_by_its_type_and_screen() {
    let text = |text: &str| Value::Choice(text.to_owned());
    for (kind, pixels, format) in [
        ("cxdlp", [15120, 6230], Format::Cxdlp),
        ("cxdlpv4", [7680, 4320], Format::CxdlpV4 { pairs: false }),
        ("cxdlpv4", [15120, 6230], Format::CxdlpV4 { pairs: true }),
    ] {
        let mut own = photon_p1_max();
        own.name = "Mine".to_owned();
        for (setting, value) in [
            ("file_type", text(kind)),
            ("pixels_x", Value::Int(pixels[0])),
            ("pixels_y", Value::Int(pixels[1])),
        ] {
            let setting = ParamName::new(setting).unwrap();
            own.set(&setting, value).unwrap();
        }

        assert_eq!(file_kind(&MachineValues::of(&own)).format, format, "{kind}");
    }
}
