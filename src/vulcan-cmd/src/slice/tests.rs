// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_graph::scene::EDIT_SUPPORTS;
use vulcan_graph::scene::{self, MODEL, PLATE, SLICE};
use vulcan_graph::{KindId, ObjectId, ParamName, ParamValues, Value};
use vulcan_io::write_stl;
use vulcan_profile::{Kind, Profile};
use vulcan_task::PoolConfig;

use super::{SliceInfo, SliceState, lock};
use crate::CommandError;
use crate::engine::{Engine, EngineConfig, Ran};
use crate::fixtures::cmd;
use crate::mesh_facts::Lookup;
use crate::{FixAct, JobId, JobState};

/// A folder for one test, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-slice-{test}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_io::recycle(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

/// An engine with a 10 mm box in the middle of a plate of 200 x 200 pixels.
struct Plate {
    engine: Engine,
    plate: ObjectId,
    model: ObjectId,
}

/// A box with sides of 10 millimetres, as its lowest and highest corner.
const CUBE: (Vec3, Vec3) = (Vec3::ZERO, Vec3::splat(10.0));

/// Writes the boxes, each from its lowest to its highest corner in millimetres, to `path` as one
/// mesh.
fn box_file(path: &Path, boxes: &[(Vec3, Vec3)]) {
    let corners = boxes
        .iter()
        .flat_map(|&(low, high)| {
            (0..8).map(move |corner: u32| {
                let side = |bit: u32, low, high| if corner & bit == 0 { low } else { high };
                Vec3::new(
                    side(1, low.x, high.x),
                    side(2, low.y, high.y),
                    side(4, low.z, high.z),
                )
            })
        })
        .collect();
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let triangles = (0..boxes.len() as u32)
        .flat_map(|index| {
            faces.into_iter().flat_map(move |face| {
                let [a, b, c, d] = face.map(|corner| index * 8 + corner);
                [[a, b, c], [a, c, d]]
            })
        })
        .collect();
    let mesh = Mesh::new(corners, triangles);
    write_stl(path, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
}

/// A resin with every needed value, except the one called `without`.
fn resin(without: &str) -> Profile {
    let mut resin = Profile::new(Kind::Resin, "My grey");
    let mut needed = vec![
        ("layer_height".to_owned(), 0.1),
        ("exposure".to_owned(), 2.0),
        ("bottom_exposure".to_owned(), 30.0),
    ];
    for prefix in ["bottom", "normal"] {
        needed.push((format!("{prefix}_lift_1"), 5.0));
        needed.push((format!("{prefix}_lift_1_speed"), 1.0));
        needed.push((format!("{prefix}_return_1_speed"), 1.0));
    }
    for (setting, number) in needed {
        if setting == without {
            continue;
        }
        let setting = ParamName::new(&setting).unwrap();
        let Value::Number { unit, .. } = resin.values[&setting] else {
            panic!("{} is not a number", setting.as_str());
        };
        let value = Value::Number {
            value: number,
            unit,
        };
        resin.set(&setting, value).unwrap();
    }
    resin
}

fn first(engine: &Engine, kind: &str) -> ObjectId {
    let kind = KindId::parse(kind).unwrap();
    let document = engine.session().editor().document();
    document.objects_of_kind(&kind).next().unwrap().id()
}

fn settings(settings: &[(&str, Value)]) -> ParamValues {
    settings
        .iter()
        .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
        .collect()
}

impl Plate {
    fn new(folder: &Folder, workers: usize, resin: &Profile) -> Plate {
        Plate::holding(folder, workers, resin, &[CUBE])
    }

    /// An engine with the `boxes` as one model in the middle of the plate.
    fn holding(folder: &Folder, workers: usize, resin: &Profile, boxes: &[(Vec3, Vec3)]) -> Plate {
        let mut engine = Engine::new(EngineConfig {
            data: folder.0.join(format!("data-{workers}")),
            pool: PoolConfig {
                workers,
                screen_workers: 0,
            },
            memory_limit_bytes: None,
            mods: Vec::new(),
            steps: Vec::new(),
            pictures: None,
        })
        .unwrap();
        let stl = folder.0.join("box.stl");
        box_file(&stl, boxes);
        let paths = Value::List(vec![Value::Path(stl)]);
        let import = engine
            .run(&cmd("file.import"), &settings(&[("paths", paths)]), None)
            .unwrap();
        let plate = first(&engine, PLATE);
        let mut made = Plate {
            engine,
            plate,
            model: plate,
        };
        made.finish(import);
        made.model = first(&made.engine, MODEL);

        made.set_machine(&[("pixels_x", Value::Int(200)), ("pixels_y", Value::Int(200))]);
        made.set_plate("resin", resin.to_text());
        let step = first(&made.engine, SLICE);
        for (setting, value) in &resin.values {
            made.set_step(step, setting.as_str(), value.clone());
        }
        made.settle();
        made
    }

    fn run(&mut self, command: &str, given: &[(&str, Value)]) -> Ran {
        self.engine
            .run(&cmd(command), &settings(given), None)
            .unwrap()
    }

    fn set_plate(&mut self, setting: &str, text: String) {
        let plate = self.plate;
        self.run(
            "object.set",
            &[
                ("objects", Value::RefList(vec![plate])),
                ("name", Value::Text(setting.to_owned())),
                ("value", Value::Text(text)),
            ],
        );
    }

    /// Changes settings of the machine the plate holds.
    fn set_machine(&mut self, changes: &[(&str, Value)]) {
        let document = self.engine.session().editor().document();
        let machine = ParamName::new("machine").unwrap();
        let held = document.object(self.plate).unwrap().value(&machine);
        let Some(Value::Text(text)) = held else {
            panic!("the plate has no machine");
        };
        let mut machine = Profile::from_text(text).unwrap();
        for (setting, value) in changes {
            let setting = ParamName::new(setting).unwrap();
            machine.set(&setting, value.clone()).unwrap();
        }
        self.set_plate("machine", machine.to_text());
    }

    fn set_step(&mut self, step: ObjectId, setting: &str, value: Value) {
        self.run(
            "step.set",
            &[
                ("step", Value::Ref(Some(step))),
                ("name", Value::Text(setting.to_owned())),
                ("value", value),
            ],
        );
    }

    /// Moves the box `x` millimetres further along x.
    fn move_box(&mut self, x: f64) {
        let document = self.engine.session().editor().document();
        let place = scene::steps_of(document, self.model)[1];
        let setting = ParamName::new("move").unwrap();
        let Some(&Value::Point3(at)) = document.object(place).unwrap().value(&setting) else {
            panic!("the box has no place");
        };
        self.set_step(place, "move", Value::Point3(at + DVec3::X * x));
        self.settle();
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.engine.pump();
            if self.engine.is_settled() {
                return;
            }
            assert!(Instant::now() < deadline, "the steps did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Pumps until the job has ended, and gives how it ended.
    fn finish(&mut self, ran: Ran) -> Option<JobState> {
        let Ran::Job(job) = ran else {
            panic!("no job was started");
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.engine.pump();
            let state = self.job(job);
            if state != Some(JobState::Running) {
                self.settle();
                return state;
            }
            assert!(Instant::now() < deadline, "the job did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn job(&self, job: JobId) -> Option<JobState> {
        let mut jobs = self.engine.jobs().iter();
        jobs.find(|info| info.id == job)
            .map(|info| info.state.clone())
    }

    fn start(&mut self) -> Ran {
        let plate = Value::Ref(Some(self.plate));
        self.run("slice.run", &[("plate", plate)])
    }

    fn slice(&mut self) {
        let ran = self.start();
        self.finish(ran);
        assert_eq!(self.info().state, SliceState::Ready);
    }

    fn save(&mut self, path: &Path) -> Option<JobState> {
        let ran = self.run("slice.save", &[("path", Value::Path(path.to_owned()))]);
        self.finish(ran)
    }

    fn info(&self) -> SliceInfo {
        self.engine.slice(self.plate)
    }

    fn text(&self, message: &vulcan_graph::Message) -> String {
        self.engine.session().registry().text(message)
    }

    /// Why the slice is out of date, as a person reads it.
    fn out_of_date(&self) -> String {
        match self.info().state {
            SliceState::OutOfDate { why } => self.text(&why),
            state => panic!("the slice is not out of date but {state:?}"),
        }
    }
}

#[test]
fn the_layers_have_the_same_bytes_with_1_and_8_workers() {
    let folder = Folder::new("workers");
    let [one, eight] = [1, 8].map(|workers| {
        let mut plate = Plate::new(&folder, workers, &resin(""));
        plate.slice();
        assert_eq!(plate.info().layers, 100);
        let file = folder.0.join(format!("{workers}.pp1m"));
        plate.save(&file);
        fs::read(file).unwrap()
    });
    assert!(one == eight, "the two print files differ");
}

#[test]
fn stop_and_a_change_leave_the_last_good_slice() {
    let folder = Folder::new("stop");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    plate.slice();
    let good = plate.info().numbers;

    plate.move_box(20.0);
    let Ran::Job(job) = plate.start() else {
        panic!("no job was started");
    };
    assert_eq!(plate.info().state, SliceState::Running);
    assert!(plate.engine.cancel_job(job));
    assert_eq!(plate.info().state, SliceState::Stopped { why: None });
    assert_eq!(plate.info().numbers, good);

    let Ran::Job(job) = plate.start() else {
        panic!("no job was started");
    };
    plate.move_box(30.0);
    assert_ne!(plate.job(job), Some(JobState::Running));
    let info = plate.info();
    let SliceState::Stopped { why: Some(why) } = info.state else {
        panic!("the slice is {:?}", info.state);
    };
    assert_eq!(plate.text(&why), "box was moved");
    assert_eq!(info.numbers, good);
}

#[test]
fn a_new_model_without_facts_stops_the_save() {
    let folder = Folder::new("unread");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    plate.slice();
    let paths = Value::List(vec![Value::Path(folder.0.join("box.stl"))]);
    let import = plate.run("file.import", &[("paths", paths)]);
    plate.finish(import);
    let engine = &plate.engine;
    // The plate as it is read before the facts of any mesh have arrived.
    lock(&engine.slices).refresh(
        engine.session().editor().document(),
        engine.evaluator(),
        &|_| Lookup::Working,
    );
    assert!(plate.out_of_date().ends_with(" is still being worked out"));
    let why = plate.info().cannot_save.unwrap().why;
    assert!(plate.text(&why).ends_with(" is still being worked out."));
}

#[test]
fn undo_makes_the_slice_good_again() {
    let folder = Folder::new("undo");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    plate.slice();
    plate.move_box(20.0);
    assert_eq!(plate.out_of_date(), "box was moved");
    plate.run("edit.undo", &[]);
    plate.settle();
    assert_eq!(plate.info().state, SliceState::Ready);
}

#[test]
fn a_new_exposure_keeps_the_slice() {
    let folder = Folder::new("exposure");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    plate.slice();
    let time = |plate: &Plate| plate.info().numbers.unwrap().time_s.unwrap();
    let before = time(&plate);
    let step = first(&plate.engine, SLICE);
    let exposure = Value::Number {
        value: 3.0,
        unit: vulcan_graph::Unit::Second,
    };
    plate.set_step(step, "exposure", exposure);
    assert_eq!(plate.info().state, SliceState::Ready);
    assert!(time(&plate) > before);
}

#[test]
fn a_model_1_mm_over_the_edge_is_named_and_not_sliced() {
    let folder = Folder::new("edge");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    // The box stands in the middle of a plate 285.5 mm wide, so this puts it 1 mm over.
    plate.move_box(285.5 / 2.0 - 5.0 + 1.0);
    let why = plate.info().cannot_slice.unwrap().why;
    assert_eq!(plate.text(&why), "box is partly outside the build volume.");
    let given = settings(&[("plate", Value::Ref(Some(plate.plate)))]);
    assert!(plate.engine.run(&cmd("slice.run"), &given, None).is_err());
}

#[test]
fn a_missing_exposure_stops_the_save() {
    let folder = Folder::new("missing");
    let mut plate = Plate::new(&folder, 2, &resin("bottom_exposure"));
    plate.slice();
    let refusal = plate.info().cannot_save.unwrap();
    assert_eq!(plate.text(&refusal.why), "My grey has no bottom exposure.");
    let setting = ParamName::new("bottom_exposure").unwrap();
    assert_eq!(refusal.fix.unwrap().act, FixAct::FillIn { setting });
    let file = folder.0.join("kit.pp1m");
    let given = settings(&[("path", Value::Path(file.clone()))]);
    assert!(plate.engine.run(&cmd("slice.save"), &given, None).is_err());
    assert!(!file.exists());
}

#[test]
fn a_save_into_a_missing_folder_keeps_the_slice() {
    let folder = Folder::new("folder");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    plate.slice();
    let ended = plate.save(&folder.0.join("nowhere").join("kit.pp1m"));
    assert!(matches!(ended, Some(JobState::Failed(_))), "{ended:?}");
    assert_eq!(plate.info().state, SliceState::Ready);
    assert_eq!(plate.info().cannot_save, None);
}

#[test]
fn a_renamed_model_keeps_the_slice_and_saves() {
    let folder = Folder::new("rename");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    plate.slice();
    let model = plate.model;
    plate.run(
        "object.set",
        &[
            ("objects", Value::RefList(vec![model])),
            ("name", Value::Text("name".to_owned())),
            ("value", Value::Text("part".to_owned())),
        ],
    );
    assert_eq!(plate.info().state, SliceState::Ready);
    assert_eq!(plate.info().cannot_save, None);
}

#[test]
fn work_on_a_model_beside_the_plate_does_not_stop_the_slicing() {
    let folder = Folder::new("beside");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    let paths = Value::List(vec![Value::Path(folder.0.join("box.stl"))]);
    let import = plate.run("file.import", &[("paths", paths)]);
    plate.finish(import);
    let printed = plate.model;
    let kind = KindId::parse(MODEL).unwrap();
    let document = plate.engine.session().editor().document();
    let second = document
        .objects_of_kind(&kind)
        .map(|model| model.id())
        .find(|&model| model != printed);
    plate.model = second.unwrap();
    plate.move_box(400.0);
    let parked = plate.model;

    let Ran::Job(job) = plate.start() else {
        panic!("no job was started");
    };
    plate.run(
        "step.add",
        &[
            ("model", Value::Ref(Some(parked))),
            ("kind", Value::Text("step.repair".to_owned())),
        ],
    );
    assert_eq!(plate.job(job), Some(JobState::Running));
    plate.finish(Ran::Job(job));
    assert_eq!(plate.info().state, SliceState::Ready);
}

#[test]
fn a_picture_that_was_begun_is_shown_before_the_next_one() {
    let folder = Folder::new("drag");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    let id = plate.plate;
    plate.engine.look_at(id, 0);
    plate.engine.look_at(id, 50);
    let mut shown = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    while shown.last() != Some(&50) {
        assert!(Instant::now() < deadline, "the layers were not drawn");
        plate.engine.pump();
        let seen = plate.engine.seen_layer(id).map(|seen| seen.index);
        shown.extend(seen.filter(|index| shown.last() != Some(index)));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(shown, [0, 50]);
}

#[test]
fn a_layer_too_thick_for_the_machine_is_not_sliced() {
    let folder = Folder::new("thick");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    let step = first(&plate.engine, SLICE);
    let thick = Value::Number {
        value: 0.2,
        unit: vulcan_graph::Unit::Millimetre,
    };
    plate.set_step(step, "layer_height", thick);
    let refusal = plate.info().cannot_slice.unwrap();
    assert_eq!(
        plate.text(&refusal.why),
        "The machine cannot print a layer height of 0.2 mm, only 0.02 to 0.15 mm."
    );
    let setting = ParamName::new("layer_height").unwrap();
    assert_eq!(refusal.fix.unwrap().act, FixAct::FillIn { setting });
}

#[test]
fn a_wide_layer_is_reported_with_its_force() {
    let folder = Folder::new("peel");
    let slab = (Vec3::ZERO, Vec3::new(100.0, 100.0, 2.0));
    let cube = (Vec3::new(40.0, 40.0, 2.0), Vec3::new(60.0, 60.0, 22.0));
    let mut plate = Plate::holding(&folder, 2, &resin(""), &[slab, cube]);
    let limit = Value::Number {
        value: 5.0,
        unit: vulcan_graph::Unit::Newton,
    };
    plate.set_machine(&[("peel_limit", limit)]);
    plate.slice();
    let peel = plate.info().numbers.unwrap().peel.unwrap();
    // The slab is the 20 layers from 0, and the cube on it is small enough to stay under.
    assert_eq!(peel.over, std::iter::once(0..20).collect::<Vec<_>>());
    assert!(peel.layer < 20, "{peel:?}");
    assert!(peel.force_n > 5.0, "{peel:?}");
    let problems = plate.engine.problems();
    let [problem] = &problems[..] else {
        panic!("{problems:?}");
    };
    let want = format!(
        "Layer {} pulls with about {:.0} N, over the limit of 5 N. Not calibrated for your printer.",
        peel.layer + 1,
        peel.force_n
    );
    assert_eq!(plate.text(&problem.text), want);
    let [fix] = &problem.fixes[..] else {
        panic!("{problem:?}");
    };
    assert_eq!(fix.act, FixAct::ShowLayer(peel.layer));
}

#[test]
fn saving_with_a_lost_edit_asks_first() {
    let folder = Folder::new("lost");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    let spot = Value::Spot {
        at: DVec3::new(5.0, 5.0, 0.0),
        facing: -DVec3::Z,
        origin: 0,
    };
    let model = Value::Ref(Some(plate.model));
    let ran = plate.run(
        "support.place",
        &[("model", model.clone()), ("spot", spot.clone())],
    );
    plate.finish(ran);
    let spots = Value::List(vec![spot]);
    let ran = plate.run("support.remove", &[("model", model), ("spots", spots)]);
    plate.finish(ran);
    // Without the edit that added the support, the edit that removes it has nothing to remove.
    let step = first(&plate.engine, EDIT_SUPPORTS);
    plate.run(
        "step.switch_item",
        &[
            ("step", Value::Ref(Some(step))),
            ("setting", Value::Text("edits".to_owned())),
            ("item", Value::Int(1)),
            ("on", Value::Bool(false)),
        ],
    );
    plate.settle();
    plate.slice();
    let problems = plate.engine.problems();
    let lost = problems
        .iter()
        .find(|problem| plate.text(&problem.text).contains("lost"))
        .expect("the lost edit is a problem");
    assert_eq!(plate.text(&lost.text), "box: 1 support lost its place.");
    let labels: Vec<String> = lost
        .fixes
        .iter()
        .map(|fix| plate.text(&fix.label))
        .collect();
    assert_eq!(labels, ["Go to", "Remove"]);

    let file = folder.0.join("kit.pp1m");
    let mut given = vec![("path", Value::Path(file.clone()))];
    let refused = plate
        .engine
        .run(&cmd("slice.save"), &settings(&given), None);
    let Err(CommandError::Failed(why)) = refused else {
        panic!("the save was not refused: {refused:?}");
    };
    assert_eq!(plate.text(&why), "1 hand edit lost its place. Save anyway?");
    assert!(!file.exists());
    given.push(("lost_edits", Value::Int(1)));
    let ran = plate.run("slice.save", &given);
    assert_eq!(plate.finish(ran), Some(JobState::Done));
    assert!(file.exists());
}
