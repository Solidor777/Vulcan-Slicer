// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use vulcan_graph::scene::PLATE;
use vulcan_graph::{KindId, ObjectId, ParamName, ParamValues, Value};
use vulcan_profile::{Kind, Profile};
use vulcan_resin::print::{Exposures, FileKind, Format, LayerFile, Moves, Picture};
use vulcan_resin::print::{PrintSettings, TimesWay, Travel};
use vulcan_resin::print::{pack, picture_sizes, write_print};
use vulcan_resin::raster::{Edges, LayerRuns, Run, Screen};
use vulcan_task::PoolConfig;

use super::{SharedLibrary, lock};
use crate::engine::{Engine, EngineConfig, Ran};
use crate::fixtures::{Folder, cmd, pick_printer};
use crate::plate;

/// An engine in a folder of the test's own that is moved to
/// the recycle bin at the end.
pub(crate) struct Bench {
    pub(crate) folder: PathBuf,
    pub(crate) library: SharedLibrary,
    pub(crate) engine: Engine,
    /// Goes after the engine, which holds files in it.
    _recycled: Folder,
}

impl Bench {
    pub(crate) fn new(test: &str) -> Bench {
        pick_printer(&Bench::folder_of(test).join("data"));
        Bench::without_printer(test)
    }

    fn folder_of(test: &str) -> PathBuf {
        let name = format!("vulcan-profiles-{test}-{}", std::process::id());
        std::env::temp_dir().join(name)
    }

    /// An engine in which no printer was ever picked.
    pub(crate) fn without_printer(test: &str) -> Bench {
        let folder = Bench::folder_of(test);
        fs::create_dir_all(&folder).unwrap();
        let engine = Engine::new(EngineConfig {
            data: folder.join("data"),
            pool: PoolConfig {
                workers: 2,
                screen_workers: 0,
            },
            memory_limit_bytes: None,
            mods: Vec::new(),
            steps: Vec::new(),
            pictures: None,
        })
        .unwrap();
        let library = Arc::clone(&engine.library);
        Bench {
            _recycled: Folder(folder.clone()),
            folder,
            library,
            engine,
        }
    }

    pub(crate) fn run(&mut self, command: &str, settings: &[(&str, Value)]) -> Ran {
        let settings: ParamValues = settings
            .iter()
            .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
            .collect();
        self.engine.run(&cmd(command), &settings, None).unwrap()
    }

    pub(crate) fn plate(&self) -> ObjectId {
        let kind = KindId::parse(PLATE).unwrap();
        let document = self.engine.session().editor().document();
        document.objects_of_kind(&kind).next().unwrap().id()
    }

    pub(crate) fn pick_resin(&mut self, resin: &str) {
        let plate = Value::Ref(Some(self.plate()));
        let name = Value::Text(resin.to_owned());
        self.run("plate.set_resin", &[("plate", plate), ("name", name)]);
    }

    /// Changes a value in use for the plate, as the Slice settings do.
    pub(crate) fn change(&mut self, setting: &str, value: f64) {
        let document = self.engine.session().editor().document();
        let step = plate::slice_step(document, self.plate()).unwrap();
        let held = step.value(&ParamName::new(setting).unwrap()).unwrap();
        let &Value::Number { unit, .. } = held else {
            panic!("{setting} is a number");
        };
        let step = Value::Ref(Some(step.id()));
        self.run(
            "step.set",
            &[
                ("step", step),
                ("name", Value::Text(setting.to_owned())),
                ("value", Value::Number { value, unit }),
            ],
        );
    }

    /// The number in use for the plate.
    pub(crate) fn used(&self, setting: &str) -> f64 {
        let document = self.engine.session().editor().document();
        let step = plate::slice_step(document, self.plate()).unwrap();
        number(step.value(&ParamName::new(setting).unwrap()).unwrap())
    }

    /// Saves a resin with the exposures given.
    pub(crate) fn resin(&self, name: &str, exposure: f64, bottom_exposure: f64) {
        let mut resin = Profile::new(Kind::Resin, name);
        for (setting, value) in [("exposure", exposure), ("bottom_exposure", bottom_exposure)] {
            let setting = ParamName::new(setting).unwrap();
            let &Value::Number { unit, .. } = &resin.values[&setting] else {
                panic!("an exposure is a number");
            };
            resin.set(&setting, Value::Number { value, unit }).unwrap();
        }
        lock(&self.library).save(resin).unwrap();
    }
}

fn number(value: &Value) -> f64 {
    match value {
        Value::Number { value, .. } => *value,
        other => panic!("{other:?} is no number"),
    }
}

#[test]
fn saving_a_resin_in_use_updates_the_project_in_one_entry() {
    let mut bench = Bench::new("save-in-use");
    bench.resin("My grey", 2.4, 30.0);
    bench.pick_resin("My grey");
    bench.change("exposure", 2.6);
    let entries = bench.engine.session().editor().history().undo_len();

    bench.run(
        "profile.set",
        &[
            ("kind", Value::Choice("resin".to_owned())),
            ("name", Value::Text("My grey".to_owned())),
            (
                "values",
                Value::Text(r#"{"exposure": 2.5, "bottom_exposure": 35}"#.to_owned()),
            ),
        ],
    );

    assert_eq!(bench.used("exposure"), 2.6);
    assert_eq!(bench.used("bottom_exposure"), 35.0);
    let document = bench.engine.session().editor().document();
    let picked = plate::picked_resin(document, bench.plate()).unwrap();
    assert_eq!(
        number(&picked.values[&ParamName::new("exposure").unwrap()]),
        2.5
    );
    let changed = plate::changes(document, bench.plate());
    assert_eq!(changed, [ParamName::new("exposure").unwrap()]);
    let history = bench.engine.session().editor().history();
    assert_eq!(history.undo_len(), entries + 1);
    bench.run("edit.undo", &[]);
    assert_eq!(bench.used("bottom_exposure"), 30.0);
}

/// Writes a print file of one layer, lit all over, under the ending of its settings.
fn print_file(folder: &std::path::Path, settings: &PrintSettings) -> PathBuf {
    let target = folder.join(format!("tile.{}", settings.file.ending));
    let mut file = LayerFile::create(&folder.join("layers.zip")).unwrap();
    let [width, height] = settings.screen.pixels;
    let lit = Run {
        length: width * height,
        grey: 255,
    };
    let runs = LayerRuns::from_runs(width, height, [lit]);
    let once = &settings.exposures;
    file.add(pack(&runs, &[], once, &settings.screen, &settings.file))
        .unwrap();
    let previews: Vec<Picture> = picture_sizes(&settings.file)
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![255; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    let layers = file.finish().unwrap();
    write_print(&target, settings, &layers, &previews, &mut |_| true).unwrap();
    target
}

#[test]
fn a_resin_reads_out_of_a_print_file() {
    let mut bench = Bench::new("print-file");
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    let moves = Moves {
        lift: [travel(3.0, 1.0), travel(4.0, 2.5)],
        down_speed_mm_s: [4.0, 0.75],
        rest_before_exposure_s: 1.0,
        rest_before_lift_s: 0.25,
        rest_after_lift_s: 0.5,
    };
    let settings = PrintSettings {
        machine: "Test machine".to_owned(),
        screen: Screen {
            pixels: [64, 48],
            size_mm: [64.0, 48.0],
            mirrored: true,
        },
        build_height_mm: 100.0,
        layer_mm: 0.05,
        exposure_s: 2.5,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: 33.0,
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: 4,
        transition_layers: 3,
        bottom: moves,
        normal: moves,
        edges: Edges {
            smooth: false,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: "Test resin".to_owned(),
        resin_maker: "Test maker".to_owned(),
        resin_type: "test type".to_owned(),
        film: "Test film".to_owned(),
        density_g_ml: 1.15,
        vat_celsius: 30.0,
        file: FileKind {
            format: Format::Pwsz,
            ending: "pp1m".to_owned(),
        },
    };
    let path = print_file(&bench.folder, &settings);

    bench.run("profile.import", &[("path", Value::Path(path))]);

    let resin = lock(&bench.library)
        .get(Kind::Resin, "Test resin")
        .cloned()
        .unwrap();
    let value = |setting: &str| resin.values[&ParamName::new(setting).unwrap()].clone();
    assert_eq!(
        value("values_from"),
        Value::Text("read from tile.pp1m".to_owned())
    );
    assert_eq!(value("machine"), Value::Text("Test machine".to_owned()));
    assert_eq!(value("edges"), Value::Choice("off".to_owned()));
    assert_eq!(value("bottom_layers"), Value::Int(4));
    assert_eq!(number(&value("exposure")), 2.5);
    assert_eq!(number(&value("normal_lift_2_speed")), 2.5);
    assert_eq!(number(&value("bottom_return_1_speed")), 4.0);
    assert!(resin.missing().is_empty());
}

#[test]
fn saving_to_a_resin_writes_only_what_the_project_changed() {
    let mut bench = Bench::new("save-changed");
    bench.resin("My grey", 2.4, 30.0);
    bench.pick_resin("My grey");
    // The resin is tuned after the project took its values.
    bench.resin("My grey", 2.6, 30.0);
    bench.resin("Other", 3.0, 40.0);
    bench.change("bottom_exposure", 31.0);
    let plate = Value::Ref(Some(bench.plate()));
    let settings = |name: &str| {
        [
            ("kind", Value::Choice("resin".to_owned())),
            ("name", Value::Text(name.to_owned())),
            ("plate", plate.clone()),
        ]
    };

    bench.run("profile.save_from_project", &settings("My grey"));
    let params: ParamValues = settings("Other")
        .iter()
        .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
        .collect();
    let refused = bench
        .engine
        .run(&cmd("profile.save_from_project"), &params, None);

    assert!(refused.is_err());
    let saved = |resin: &str, setting: &str| {
        let resin = lock(&bench.library).get(Kind::Resin, resin).cloned();
        number(&resin.unwrap().values[&ParamName::new(setting).unwrap()])
    };
    assert_eq!(saved("My grey", "exposure"), 2.6);
    assert_eq!(saved("My grey", "bottom_exposure"), 31.0);
    assert_eq!(saved("Other", "exposure"), 3.0);
    assert_eq!(bench.used("exposure"), 2.6);
}

#[test]
fn undo_after_a_rename_keeps_the_new_name() {
    let mut bench = Bench::new("rename-undo");
    bench.resin("My grey", 2.4, 30.0);
    bench.pick_resin("My grey");
    bench.change("exposure", 2.6);

    bench.run(
        "profile.rename",
        &[
            ("kind", Value::Choice("resin".to_owned())),
            ("name", Value::Text("My grey".to_owned())),
            ("to", Value::Text("Grey two".to_owned())),
        ],
    );
    bench.run("edit.undo", &[]);

    assert_eq!(bench.used("exposure"), 2.4);
    let document = bench.engine.session().editor().document();
    let picked = plate::picked_resin(document, bench.plate()).unwrap();
    assert_eq!(picked.name, "Grey two");
    assert!(lock(&bench.library).get(Kind::Resin, "Grey two").is_some());
}

#[test]
fn a_copied_and_renamed_machine_keeps_its_name_in_print_files() {
    let mut bench = Bench::new("print-name");
    bench.resin("My grey", 2.4, 30.0);
    bench.pick_resin("My grey");
    let machine = |name: &str| {
        [
            ("kind", Value::Choice("machine".to_owned())),
            ("name", Value::Text(name.to_owned())),
        ]
    };
    let mut changed = machine("Photon P1 Max").to_vec();
    changed.push(("values", Value::Text(r#"{"mirrored": false}"#.to_owned())));
    bench.run("profile.set", &changed);
    let mut renamed = machine("My Photon P1 Max").to_vec();
    renamed.push(("to", Value::Text("Workshop".to_owned())));
    bench.run("profile.rename", &renamed);
    let document = bench.engine.session().editor().document();
    let settings = plate::print_settings(document, bench.plate()).unwrap();
    assert_eq!(settings.machine, "Anycubic Photon P1 Max");

    let file = print_file(&bench.folder, &settings);
    let import = [
        ("kind", Value::Choice("resin".to_owned())),
        ("name", Value::Text("Read".to_owned())),
        ("path", Value::Path(file)),
    ];
    bench.run("profile.import", &import);

    let read = lock(&bench.library).get(Kind::Resin, "Read").cloned();
    let of = &read.unwrap().values[&ParamName::new("machine").unwrap()];
    assert_eq!(*of, Value::Text("Photon P1 Max".to_owned()));
}

#[test]
fn a_resin_is_read_from_each_kind_of_file() {
    let mut bench = Bench::new("each-file");
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    let moves = Moves {
        lift: [travel(6.0, 1.0), travel(0.0, 0.0)],
        down_speed_mm_s: [2.0, 0.0],
        rest_before_exposure_s: 1.0,
        rest_before_lift_s: 0.0,
        rest_after_lift_s: 0.0,
    };
    for (format, ending, print_name, machine, file, called) in [
        (
            Format::Goo,
            "goo",
            "Elegoo Saturn 3",
            "Elegoo Saturn 3",
            "from goo",
            "Test resin",
        ),
        (
            Format::Ctb,
            "ctb",
            "Elegoo Saturn",
            "Elegoo Saturn",
            "from ctb",
            "from ctb",
        ),
        (
            Format::Anycubic { version: 517 },
            "px6s",
            "Photon Mono X 6Ks",
            "Anycubic Photon Mono X 6Ks",
            "from px6s",
            "from px6s",
        ),
    ] {
        let settings = PrintSettings {
            machine: print_name.to_owned(),
            screen: Screen {
                pixels: [64, 48],
                size_mm: [64.0, 48.0],
                mirrored: true,
            },
            build_height_mm: 100.0,
            layer_mm: 0.05,
            exposure_s: 2.5,
            exposures: Exposures::default(),
            support_exposure_s: None,
            bottom_exposure_s: 33.0,
            light_power: 1.0,
            bottom_light_power: 1.0,
            bottom_layers: 4,
            transition_layers: 3,
            bottom: moves,
            normal: moves,
            edges: Edges {
                smooth: true,
                faintest_grey: 0,
                blur_mm: 0.0,
            },
            smooth_between_layers: false,
            resin: "Test resin".to_owned(),
            resin_maker: "Test maker".to_owned(),
            resin_type: "test type".to_owned(),
            film: "Test film".to_owned(),
            density_g_ml: 1.15,
            vat_celsius: 30.0,
            file: FileKind {
                format,
                ending: ending.to_owned(),
            },
        };
        let holds_power = matches!(format, Format::Ctb | Format::Goo);
        let settings = PrintSettings {
            light_power: 0.5,
            bottom_light_power: 0.2,
            ..settings
        };
        let path = bench.folder.join(format!("{file}.{ending}"));
        fs::rename(print_file(&bench.folder, &settings), &path).unwrap();

        bench.run("profile.import", &[("path", Value::Path(path))]);

        let resin = lock(&bench.library).get(Kind::Resin, called).cloned();
        let resin = resin.unwrap_or_else(|| panic!("no resin called {called}"));
        let value = |setting: &str| resin.values[&ParamName::new(setting).unwrap()].clone();
        assert_eq!(number(&value("exposure")), 2.5, "{ending}");
        assert_eq!(number(&value("bottom_exposure")), 33.0, "{ending}");
        assert_eq!(number(&value("normal_lift_1")), 6.0, "{ending}");
        assert_eq!(number(&value("bottom_lift_1_speed")), 1.0, "{ending}");
        assert!((number(&value("density")) - 1.15).abs() < 0.01, "{ending}");
        let powers = if holds_power { [0.5, 0.2] } else { [1.0, 1.0] };
        let read = ["light_power", "bottom_light_power"].map(|setting| number(&value(setting)));
        assert_eq!(read, powers, "{ending}");
        assert_eq!(value("film"), Value::Text(String::new()), "{ending}");
        assert_eq!(value("maker"), Value::Text(String::new()), "{ending}");
        assert_eq!(
            value("machine"),
            Value::Text(machine.to_owned()),
            "{ending}"
        );
    }
}

#[test]
fn a_later_picture_of_a_print_file_reads_as_the_support_exposure() {
    let mut bench = Bench::new("support-time");
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    let moves = Moves {
        lift: [travel(6.0, 1.0), travel(0.0, 0.0)],
        down_speed_mm_s: [2.0, 0.0],
        rest_before_exposure_s: 1.0,
        rest_before_lift_s: 0.0,
        rest_after_lift_s: 0.0,
    };
    let settings = PrintSettings {
        machine: "Elegoo Saturn".to_owned(),
        screen: Screen {
            pixels: [64, 48],
            size_mm: [64.0, 48.0],
            mirrored: true,
        },
        build_height_mm: 100.0,
        layer_mm: 0.05,
        exposure_s: 2.5,
        exposures: Exposures {
            way: TimesWay::Again,
            added_s: vec![1.0],
            shades: Vec::new(),
        },
        support_exposure_s: Some(3.5),
        bottom_exposure_s: 33.0,
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: 1,
        transition_layers: 0,
        bottom: moves,
        normal: moves,
        edges: Edges {
            smooth: false,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: "Two times".to_owned(),
        resin_maker: String::new(),
        resin_type: String::new(),
        film: String::new(),
        density_g_ml: 1.15,
        vat_celsius: 30.0,
        file: FileKind {
            format: Format::Ctb,
            ending: "ctb".to_owned(),
        },
    };
    let path = bench.folder.join("two.ctb");
    let mut file = LayerFile::create(&bench.folder.join("layers.bin")).unwrap();
    let lit = Run {
        length: 64 * 48,
        grey: 255,
    };
    let runs = LayerRuns::from_runs(64, 48, [lit]);
    for index in 0..3 {
        let later = if index == 0 {
            Vec::new()
        } else {
            vec![runs.clone()]
        };
        file.add(pack(
            &runs,
            &later,
            &settings.exposures,
            &settings.screen,
            &settings.file,
        ))
        .unwrap();
    }
    let previews: Vec<Picture> = picture_sizes(&settings.file)
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![255; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    let layers = file.finish().unwrap();
    write_print(&path, &settings, &layers, &previews, &mut |_| true).unwrap();

    bench.run("profile.import", &[("path", Value::Path(path))]);

    let resins = lock(&bench.library);
    let resin = resins.get(Kind::Resin, "two").unwrap();
    let value = |setting: &str| resin.values[&ParamName::new(setting).unwrap()].clone();
    assert_eq!(number(&value("exposure")), 2.5);
    assert_eq!(number(&value("support_exposure")), 3.5);
}
