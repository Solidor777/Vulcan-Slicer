// SPDX-License-Identifier: AGPL-3.0-only
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::outlines::{CutPlan, PlateSpot, SolidToCut};
use vulcan_geom::weld::join_equal_corners;
use vulcan_graph::scene::EDIT_SUPPORTS;
use vulcan_graph::scene::{self, MODEL, PLATE, SLICE};
use vulcan_graph::{
    BodyRole, KindId, Message, ObjectId, ParamName, ParamValues, Unit, Value, built_in_name as name,
};
use vulcan_io::{read_stl, write_stl};
use vulcan_profile::{Kind, Library, Profile, photon_p1_max, start_values};
use vulcan_resin::print::{Exposures, Format, LayerFile, PrintFile, pack};
use vulcan_resin::raster::{Edges, LayerRuns, Rings, Screen, draw};
use vulcan_resin::repair::LayerRepair;
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext};

use super::{
    BodyState, ExposureOf, RepairSum, SeenLayer, SliceInfo, SliceState, TimesWay, lock, run,
};
use crate::checks::CheckState;
use crate::engine::{Engine, EngineConfig, Ran};
use crate::fixtures::{cmd, pick_printer};
use crate::mesh_facts::Lookup;
use crate::plate::missing;
use crate::{CommandError, FixAct, Issue, IssueKind, IssueSize, JobId, JobState, Problem};

/// A folder for one test, moved to the recycle bin at the end.
pub(super) struct Folder(PathBuf);

impl Folder {
    pub(super) fn new(test: &str) -> Folder {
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
pub(super) struct Plate {
    pub(super) engine: Engine,
    pub(super) plate: ObjectId,
    model: ObjectId,
}

/// A box with sides of 10 millimetres, as its lowest and highest corner.
const CUBE: (Vec3, Vec3) = (Vec3::ZERO, Vec3::splat(10.0));

/// Writes [`boxes_mesh`] of `boxes` to `path`.
fn box_file(path: &Path, boxes: &[(Vec3, Vec3)]) {
    let mesh = boxes_mesh(boxes);
    write_stl(path, &[(mesh.into(), DAffine3::IDENTITY)], &mut |_| true).unwrap();
}

/// The boxes, each from its lowest to its highest corner in millimetres, as one mesh. A box whose
/// corners are swapped along one axis faces inwards.
fn boxes_mesh(boxes: &[(Vec3, Vec3)]) -> Mesh {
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
    Mesh::new(corners, triangles)
}

/// A resin with every needed value, except the one called `without`.
pub(super) fn resin(without: &str) -> Profile {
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

pub(super) fn first(engine: &Engine, kind: &str) -> ObjectId {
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
    pub(super) fn holding(
        folder: &Folder,
        workers: usize,
        resin: &Profile,
        boxes: &[(Vec3, Vec3)],
    ) -> Plate {
        pick_printer(&folder.0.join(format!("data-{workers}")));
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
    pub(super) fn set_machine(&mut self, changes: &[(&str, Value)]) {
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

    pub(super) fn set_step(&mut self, step: ObjectId, setting: &str, value: Value) {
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
    pub(super) fn move_box(&mut self, x: f64) {
        let document = self.engine.session().editor().document();
        let place = scene::steps_of(document, self.model)[1];
        let setting = ParamName::new("move").unwrap();
        let Some(&Value::Point3(at)) = document.object(place).unwrap().value(&setting) else {
            panic!("the box has no place");
        };
        self.set_step(place, "move", Value::Point3(at + DVec3::X * x));
        self.settle();
    }

    pub(super) fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(300);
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
        let deadline = Instant::now() + Duration::from_secs(300);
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

    pub(super) fn slice(&mut self) {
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
fn the_end_of_a_slice_leaves_the_old_one_for_a_worker_to_drop() {
    let folder = Folder::new("replaced");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    plate.slice();
    let held_file = |plate: &Plate| {
        let held = lock(&plate.engine.slices);
        let made = held.plates[&plate.plate].made.as_ref();
        made.unwrap()._file.0.clone()
    };
    let old = held_file(&plate);

    let ran = plate.start();
    let deadline = Instant::now() + Duration::from_secs(60);
    let wait = |until: &dyn Fn() -> bool| {
        while !until() {
            assert!(Instant::now() < deadline, "waited too long");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let pool = plate.engine.pool().clone();
    // Every worker is held before the job's end is taken in, so none can drop anything.
    let (started, busy) = std::sync::mpsc::channel();
    let holds: Vec<_> = (0..2)
        .map(|_| {
            let started = started.clone();
            let (release, held) = std::sync::mpsc::channel::<()>();
            let task = pool.submit(Queue::Background, "hold", move |_| {
                started.send(()).ok();
                held.recv().ok();
            });
            (release, task)
        })
        .collect();
    busy.recv().unwrap();
    busy.recv().unwrap();
    plate.finish(ran);
    assert!(
        old.exists(),
        "the thread of the session deleted the old file"
    );
    drop(holds);
    wait(&|| !old.exists());
    assert!(held_file(&plate).exists());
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
        &BTreeSet::new(),
    );
    assert!(plate.out_of_date().ends_with(" is not ready yet"));
    let why = plate.info().cannot_save.unwrap().why;
    assert!(
        plate
            .text(&why)
            .ends_with(" is not ready yet. Try again shortly.")
    );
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
    assert_eq!(
        plate.text(&why),
        "box is partly outside the build volume. Move or scale it."
    );
    let given = settings(&[("plate", Value::Ref(Some(plate.plate)))]);
    assert!(plate.engine.run(&cmd("slice.run"), &given, None).is_err());
}

#[test]
fn a_new_light_power_keeps_the_slice() {
    let folder = Folder::new("light-power");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    plate.slice();
    let step = first(&plate.engine, SLICE);
    let half = Value::Number {
        value: 0.5,
        unit: vulcan_graph::Unit::Dimensionless,
    };

    plate.set_step(step, "light_power", half);

    assert_eq!(plate.info().state, SliceState::Ready);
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
    let deadline = Instant::now() + Duration::from_secs(300);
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
        "Layer height 0.2 mm is out of range. Use 0.02 to 0.15 mm."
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
    // The line that the layers are still being checked goes once they are.
    assert_eq!(plate.checked(IssueKind::Island), []);
    let problems = plate.engine.problems();
    let [problem] = &problems[..] else {
        panic!("{problems:?}");
    };
    let want = format!(
        "Layer {} pulls on the film with about {:.0} N, over the limit of 5 N.",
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

/// A 20 mm cube.
const BIG_CUBE: (Vec3, Vec3) = (Vec3::ZERO, Vec3::splat(20.0));

/// Screen dots of about 0.1 mm on the built-in machine.
const FINE: [(&str, Value); 2] = [
    ("pixels_x", Value::Int(2855)),
    ("pixels_y", Value::Int(2000)),
];

impl Plate {
    /// A plate with fine pixels and `boxes` as its model.
    fn fine(folder: &Folder, boxes: &[(Vec3, Vec3)]) -> Plate {
        let mut plate = Plate::holding(folder, 2, &resin(""), boxes);
        plate.set_machine(&FINE);
        plate.settle();
        plate
    }

    /// Adds a step of `kind` to the model `model` and gives it.
    fn add_step(&mut self, model: ObjectId, kind: &str) -> ObjectId {
        self.run(
            "step.add",
            &[
                ("model", Value::Ref(Some(model))),
                ("kind", Value::Text(kind.to_owned())),
            ],
        );
        self.settle();
        let steps = scene::steps_of(self.engine.session().editor().document(), model);
        *steps.last().unwrap()
    }

    pub(super) fn pump_until(&mut self, done: impl Fn(&Engine) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.engine.pump();
            if done(&self.engine) {
                return;
            }
            assert!(Instant::now() < deadline, "the wait did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The picture of layer `index` of the plate as it is.
    fn layer(&mut self, index: u32) -> Arc<SeenLayer> {
        self.slice();
        let plate = self.plate;
        self.engine.look_at(plate, index);
        self.pump_until(|engine| {
            engine
                .seen_layer(plate)
                .is_some_and(|seen| seen.index == index && !seen.old)
        });
        self.engine.seen_layer(plate).unwrap()
    }

    /// The issues of one kind of the plate, once its models are checked as they are.
    fn checked(&mut self, kind: IssueKind) -> Vec<Issue> {
        let plate = self.plate;
        self.settle();
        self.pump_until(|engine| engine.issues(plate).state == CheckState::Ready);
        let mut found = self.engine.issues(plate).issues.clone();
        found.retain(|issue| issue.kind == kind);
        found
    }
}

#[test]
fn a_hollow_cube_is_drawn_hollow_and_an_overlapping_one_does_not_fill_it() {
    let folder = Folder::new("hollow");
    let mut plate = Plate::fine(&folder, &[BIG_CUBE]);
    plate.add_step(plate.model, "step.hollow");
    // A wall of 2 mm, on average up to 0.2 mm thicker, round a square of 20 mm.
    let alone = plate.layer(100).area_mm2;
    assert!((143.0..=158.0).contains(&alone), "{alone}");
    // The walls alone are about 4 ml of the cube's 8.
    let resin_ml = plate.info().numbers.unwrap().resin_ml;
    assert!((3.9..4.3).contains(&resin_ml), "{resin_ml}");

    let paths = Value::List(vec![Value::Path(folder.0.join("box.stl"))]);
    let import = plate.run("file.import", &[("paths", paths)]);
    plate.finish(import);
    let document = plate.engine.session().editor().document();
    let kind = KindId::parse(MODEL).unwrap();
    let other = document
        .objects_of_kind(&kind)
        .map(|model| model.id())
        .find(|&model| model != plate.model)
        .unwrap();
    let place = |model| scene::steps_of(plate.engine.session().editor().document(), model)[1];
    let (place, other_place) = (place(plate.model), place(other));
    let document = plate.engine.session().editor().document();
    let Some(&Value::Point3(at)) = document.object(place).unwrap().value(&name("move")) else {
        panic!("the box has no place");
    };
    plate.set_step(other_place, "move", Value::Point3(at + DVec3::X * 10.0));
    plate.add_step(other, "step.hollow");
    // Two squares of 20 mm, 10 mm apart: 600 mm2 less what neither wall covers.
    let both = plate.layer(100).area_mm2;
    assert!((246.0..=272.0).contains(&both), "{both}");
}

#[test]
fn a_closed_hollow_warns_until_it_is_drilled() {
    let folder = Folder::new("drilled");
    let mut plate = Plate::fine(&folder, &[BIG_CUBE]);
    plate.add_step(plate.model, "step.hollow");
    let pockets = plate.checked(IssueKind::Trap);

    let bodies = plate.engine.evaluator().bodies(plate.model, None).unwrap();
    let cavity = bodies
        .bodies
        .iter()
        .find(|body| body.role == BodyRole::Cavity)
        .unwrap();
    let cavity_mm3: f64 = (0..cavity.mesh.faces.len())
        .map(|face| {
            let [a, b, c] = cavity.mesh.corners(face).map(|corner| corner.as_dvec3());
            a.dot(b.cross(c)) / 6.0
        })
        .sum::<f64>()
        .abs();
    let [pocket] = &pockets[..] else {
        panic!("one pocket, not {pockets:?}");
    };
    let IssueSize::VolumeMm3(volume_mm3) = pocket.size else {
        panic!("{pocket:?}");
    };
    let off = (volume_mm3 - cavity_mm3).abs() / cavity_mm3;
    assert!(off < 0.03, "{volume_mm3} for {cavity_mm3}");

    let labels: Vec<String> = pocket
        .fixes
        .iter()
        .map(|fix| plate.text(&fix.label))
        .collect();
    assert_eq!(labels, ["Drain", "Fill"]);

    // A hole in the middle of the floor.
    let holes = plate.add_step(plate.model, "step.holes");
    let spot = r#"{"spot": {"spot": {"at_mm": [10, 10, 0], "facing": [0, 0, -1]}}}"#;
    plate.run(
        "step.add_item",
        &[
            ("step", Value::Ref(Some(holes))),
            ("setting", Value::Text("holes".to_owned())),
            ("kind", Value::Text("hole".to_owned())),
            ("values", Value::Text(spot.to_owned())),
        ],
    );
    assert_eq!(plate.checked(IssueKind::Trap), []);
}

#[test]
fn a_file_that_is_already_hollow_is_checked() {
    let folder = Folder::new("already");
    // The second box has its corners swapped along x, so it faces inwards.
    let inside = (Vec3::new(18.0, 2.0, 2.0), Vec3::new(2.0, 18.0, 18.0));
    let mut plate = Plate::fine(&folder, &[BIG_CUBE, inside]);
    let pockets = plate.checked(IssueKind::Trap);
    let [pocket] = &pockets[..] else {
        panic!("one pocket, not {pockets:?}");
    };
    let IssueSize::VolumeMm3(volume_mm3) = pocket.size else {
        panic!("{pocket:?}");
    };
    assert!((volume_mm3 - 4096.0).abs() < 0.03 * 4096.0);
    assert_eq!(plate.checked(IssueKind::Island), []);
    // A cavity faces inwards as it should.
    let problems = plate.engine.problems();
    let wrong = |problem: &Problem| problem.text.key().to_string() == "problem.wrong_way";
    assert!(!problems.iter().any(wrong));
}

#[test]
fn a_tool_is_not_printed() {
    let folder = Folder::new("tool");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    let paths = Value::List(vec![Value::Path(folder.0.join("box.stl"))]);
    let import = plate.run("file.import", &[("paths", paths)]);
    plate.finish(import);
    let document = plate.engine.session().editor().document();
    let kind = KindId::parse(MODEL).unwrap();
    let other = document
        .objects_of_kind(&kind)
        .map(|model| model.id())
        .find(|&model| model != plate.model)
        .unwrap();
    plate.slice();

    // A Boolean step on the second model that names the first one.
    let kind = KindId::parse(scene::BOOLEAN).unwrap();
    let tool = plate.model;
    let last = *scene::steps_of(plate.engine.session().editor().document(), other)
        .last()
        .unwrap();
    let label = Message::parse("step.add").unwrap();
    let editor = plate.engine.session.editor_mut();
    editor
        .edit(&label, None, |tx| {
            let values = ParamValues::from([(name("with"), Value::Ref(Some(tool)))]);
            let step = tx.insert(&kind, values)?;
            scene::insert_step(tx, other, step, Some(last))
        })
        .unwrap();
    plate.engine.changed();
    plate.settle();
    // Only the model that was cut with is left to print: the two boxes stand apart.
    assert_eq!(plate.out_of_date(), "box now shapes another model");
    plate.slice();
    let ml = plate.info().numbers.unwrap().resin_ml;
    assert!((0.9..1.1).contains(&ml), "{ml}");

    let file = folder.0.join("out.stl");
    let export = plate.run("file.export", &[("path", Value::Path(file.clone()))]);
    plate.finish(export);
    let written = read_stl(&file, &mut |_| true).unwrap();
    assert_eq!(written.faces.len(), 12);
}

/// Whether every lit dot of `from` has a lit dot of `near` at most one dot away.
fn within_a_dot(from: &LayerRuns, near: &LayerRuns) -> bool {
    let [from, near] = [from, near].map(|layer| {
        let dots = layer
            .runs()
            .flat_map(|run| std::iter::repeat_n(run.grey > 127, run.length as usize));
        dots.collect::<Vec<bool>>()
    });
    let width = FINE_WIDTH;
    (0..from.len()).filter(|&dot| from[dot]).all(|dot| {
        [dot - width, dot, dot + width]
            .iter()
            .any(|&row| near[row - 1..=row + 1].contains(&true))
    })
}

/// The dots across the screen of [`FINE`].
const FINE_WIDTH: usize = 2855;

#[test]
fn a_skin_is_in_the_layers_and_in_the_exported_file() {
    let folder = Folder::new("skin");
    let mut plate = Plate::fine(&folder, &[BIG_CUBE]);
    let plain = plate.layer(100);
    let skin = plate.add_step(plate.model, "step.skin");
    plate.set_step(skin, "pattern", Value::Choice("perlin".to_owned()));
    plate.set_step(skin, "depth", Value::mm(1.0));
    plate.set_step(skin, "feature", Value::mm(4.0));
    plate.set_step(skin, "detail", Value::Int(2));
    plate.settle();
    let seen = plate.layer(100);
    assert!(
        !within_a_dot(&seen.runs, &plain.runs),
        "the layer has no skin"
    );

    let file = folder.0.join("out.stl");
    let export = plate.run("file.export", &[("path", Value::Path(file.clone()))]);
    plate.finish(export);
    let soup = read_stl(&file, &mut |_| true).unwrap();
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let prepared = Arc::clone(
        lock(&plate.engine.slices).plates[&plate.plate]
            .now
            .ready
            .as_ref()
            .unwrap(),
    );
    let (screen, height_mm) = (prepared.screen, seen.z_mm as f32);
    let mut cut = pool.submit(Queue::Background, "test", move |task: &TaskContext| {
        draw_cut(&soup, screen, height_mm, task)
    });
    let deadline = Instant::now() + Duration::from_secs(300);
    let written = loop {
        if let Some(vulcan_task::TaskEnd::Done(written)) = cut.try_take() {
            break written;
        }
        assert!(Instant::now() < deadline, "the cut did not end");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(within_a_dot(&seen.runs, &written));
    assert!(within_a_dot(&written, &seen.runs));
}

/// The layer at `height_mm` of the closed triangles `soup`, as they stand, on `screen`.
fn draw_cut(soup: &Mesh, screen: Screen, height_mm: f32, task: &TaskContext) -> LayerRuns {
    let solid = SolidToCut {
        mesh: Arc::new(join_equal_corners(soup, task).unwrap().mesh),
        shape: DAffine3::IDENTITY,
        places: vec![PlateSpot {
            turn: 0.0,
            shift: glam::DVec2::ZERO,
        }],
        skin: None,
    };
    let cut = CutPlan::new(vec![solid], &[height_mm], task)
        .unwrap()
        .outlines(0);
    let rings = Rings {
        points: &cut.points,
        ring_ends: &cut.ring_ends,
    };
    let edges = Edges {
        smooth: false,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    draw(&[rings], &screen, &edges)
}

/// The width and depth of the box round the lit pixels of `runs`, pixels.
fn lit_box(runs: &LayerRuns) -> [u32; 2] {
    let (mut low, mut high) = ([u32::MAX; 2], [0; 2]);
    let mut at = 0;
    for run in runs.runs() {
        if run.grey > 0 {
            for pixel in at..at + run.length {
                let spot = [pixel % runs.width(), pixel / runs.width()];
                for axis in 0..2 {
                    low[axis] = low[axis].min(spot[axis]);
                    high[axis] = high[axis].max(spot[axis] + 1);
                }
            }
        }
        at += run.length;
    }
    [high[0] - low[0], high[1] - low[1]]
}

impl Plate {
    /// A cube of 2 mm on a plate, with a resin for layers of 0.05 mm.
    fn small_cube(folder: &Folder) -> Plate {
        let mut resin = resin("");
        let layer = ParamName::new("layer_height").unwrap();
        let Value::Number { unit, .. } = resin.values[&layer] else {
            panic!("the layer height is a number");
        };
        resin
            .set(&layer, Value::Number { value: 0.05, unit })
            .unwrap();
        Plate::holding(folder, 4, &resin, &[(Vec3::ZERO, Vec3::splat(2.0))])
    }

    /// Gives the plate the machine called `machine` and puts the model on it.
    fn on_machine(&mut self, machine: &str) {
        let plate = Value::Ref(Some(self.plate));
        let given = [
            ("plate", plate.clone()),
            ("name", Value::Text(machine.to_owned())),
        ];
        self.run("plate.set_machine", &given);
        let arrange = self.run("plate.arrange", &[("plate", plate)]);
        self.finish(arrange);
    }
}

#[test]
fn a_plate_is_saved_as_its_machine_reads_it() {
    let folder = Folder::new("each-type");
    let mut plate = Plate::small_cube(&folder);
    for (machine, ending) in [
        ("Photon P1 Max", "pp1m"),
        ("Anycubic Photon Mono X 6Ks", "px6s"),
        ("Elegoo Saturn 3", "goo"),
        ("Elegoo Saturn", "ctb"),
        ("Prusa SL1", "sl1"),
    ] {
        plate.on_machine(machine);
        plate.slice();
        let numbers = plate.info().numbers.unwrap();
        assert_eq!(numbers.at_least, ending == "sl1", "{machine}");
        if machine == "Elegoo Saturn" {
            let wrong = folder.0.join("wrong.goo");
            let given = settings(&[("path", Value::Path(wrong.clone()))]);
            let refused = plate.engine.run(&cmd("slice.save"), &given, None);
            let Err(CommandError::Failed(why)) = refused else {
                panic!("a .goo file was not refused");
            };
            assert_eq!(plate.text(&why), "This printer reads .ctb files.");
            assert!(!wrong.exists());
        }
        let path = folder.0.join(format!("cube.{ending}"));
        assert_eq!(plate.save(&path), Some(JobState::Done), "{machine}");

        let mut print = PrintFile::open(&path).unwrap();
        assert_eq!(print.layers(), 40, "{machine}");
        assert_eq!(print.settings().exposure_s, 2.0, "{machine}");
        let screen = print.settings().screen;
        let lit = lit_box(&print.layer(20).unwrap());
        for ((lit, size_mm), pixels) in lit.into_iter().zip(screen.size_mm).zip(screen.pixels) {
            let pixel_mm = size_mm / f64::from(pixels);
            let wide_mm = f64::from(lit) * pixel_mm;
            assert!(
                (wide_mm - 2.0).abs() < 2.0 * pixel_mm,
                "{machine}: {wide_mm} mm"
            );
        }
    }
}

#[test]
fn another_machine_makes_the_slice_old() {
    let folder = Folder::new("version");
    let mut plate = Plate::small_cube(&folder);
    plate.on_machine("Anycubic Photon Mono X 6Ks");
    plate.slice();

    plate.set_machine(&[("file_version", Value::Choice("516".to_owned()))]);
    plate.settle();

    assert_eq!(plate.out_of_date(), "the printer was changed");
}

#[test]
fn a_typed_file_ending_names_the_print_file() {
    let folder = Folder::new("typed-ending");
    let mut plate = Plate::small_cube(&folder);
    plate.set_machine(&[
        ("file_type", Value::Choice("ctb".to_owned())),
        ("file_ending", Value::Text(".CTB ".to_owned())),
    ]);
    plate.slice();

    let path = folder.0.join("cube.ctb");
    assert_eq!(plate.save(&path), Some(JobState::Done));
    assert_eq!(PrintFile::open(&path).unwrap().layers(), 40);
}

/// The speck of 0.099 square millimetres between two slabs, on the pixels of a real printer.
fn specked(folder: &Folder) -> Plate {
    let slab = |z: f32, high: f32| (Vec3::new(0.0, 0.0, z), Vec3::new(5.0, 5.0, high));
    let at = Vec3::new(8.0, 2.0, 4.0);
    let speck = (at, at + Vec3::new(0.2262, 0.4458, 0.1));
    let boxes = [slab(0.0, 2.0), speck, slab(6.0, 7.0)];
    let mut plate = Plate::holding(folder, 2, &resin(""), &boxes);
    let machine = vulcan_profile::photon_p1_max();
    let pixels = ["pixels_x", "pixels_y"].map(|setting| {
        let value = machine.values[&ParamName::new(setting).unwrap()].clone();
        (setting, value)
    });
    plate.set_machine(&pixels);
    plate.settle();
    plate
}

#[test]
fn repairs_off_leave_the_layer_file_as_it_was() {
    let folder = Folder::new("unrepaired");
    let slabs = [
        CUBE,
        (Vec3::new(0.0, 0.0, 12.0), Vec3::new(10.0, 10.0, 13.0)),
    ];
    let mut plate = Plate::holding(&folder, 2, &resin(""), &slabs);
    plate.slice();

    let (prepared, made) = {
        let slices = lock(&plate.engine.slices);
        let made = slices.plates[&plate.plate].made.as_ref().unwrap();
        (Arc::clone(&made.prepared), made.layers.clone())
    };
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let path = folder.0.join("alone");
    let to = path.clone();
    let mut alone = pool.submit(Queue::Background, "test", move |task: &TaskContext| {
        let mut file = LayerFile::create(&to).unwrap();
        for layer in 0..prepared.layers {
            let looked = run::look(
                Arc::clone(&prepared),
                layer,
                layer,
                LayerRepair::default(),
                task,
            );
            let Ok((_, seen)) = looked else {
                panic!("layer {layer} cannot be drawn");
            };
            let once = Exposures::default();
            let packed = pack(&seen.runs, &[], &once, &prepared.screen, &prepared.file);
            file.add(packed).unwrap();
        }
        file.finish().unwrap()
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    let alone = loop {
        if let Some(vulcan_task::TaskEnd::Done(alone)) = alone.try_take() {
            break alone;
        }
        assert!(Instant::now() < deadline, "the layers were not drawn");
        std::thread::sleep(Duration::from_millis(5));
    };

    assert_eq!(made.facts.len(), 130);
    assert_eq!(made.facts, alone.facts);
    assert_eq!(made.rows, alone.rows);
    assert_eq!(fs::read(&made.path).unwrap(), fs::read(&path).unwrap());
    assert_eq!(plate.info().repaired, RepairSum::default());
}

#[test]
fn a_removed_speck_is_gone_from_file_preview_and_issues() {
    let folder = Folder::new("speck");
    let mut plate = specked(&folder);
    let islands = plate.checked(IssueKind::Island);
    let IssueSize::AreaMm2(area_mm2) = islands[0].size else {
        panic!("an island has no area");
    };
    // Less than one pixel of the printer below a hundredth.
    assert!((0.0994..0.1).contains(&area_mm2), "{area_mm2}");
    let fix = islands[0]
        .fixes
        .iter()
        .find(|fix| plate.text(&fix.label) == "Don't print")
        .unwrap();
    let FixAct::Run { command, params } = fix.act.clone() else {
        panic!("the button runs no command");
    };
    plate.engine.run(&command, &params, None).unwrap();
    plate.settle();
    plate.slice();

    let path = folder.0.join("speck.pp1m");
    plate.save(&path);
    let mut print = PrintFile::open(&path).unwrap();
    assert_eq!(print.layers(), 70);
    assert_eq!(print.layer(40).unwrap().lit_px(), 0);
    assert_eq!(plate.layer(40).runs.lit_px(), 0);
    assert_eq!(plate.layer(40).repair.specks, 1);
    let info = plate.info();
    assert_eq!(info.figures[40].area_mm2, 0.0);
    let repaired = RepairSum {
        specks: 1,
        joins: 0,
        skipped: 0,
        first: Some(40),
    };
    assert_eq!(info.repaired, repaired);
    // The slab above the gap stays an island.
    assert_eq!(plate.checked(IssueKind::Island).len(), 1);
}

#[test]
fn skipped_layers_are_not_in_the_file() {
    let folder = Folder::new("skipped");
    let slabs = [
        (Vec3::ZERO, Vec3::new(10.0, 10.0, 4.0)),
        (Vec3::new(0.0, 0.0, 5.0), Vec3::splat(10.0)),
    ];
    let mut plate = Plate::holding(&folder, 2, &resin(""), &slabs);
    plate.set_machine(&[
        ("file_type", Value::Choice("goo".to_owned())),
        ("file_ending", Value::Text("goo".to_owned())),
    ]);
    plate.settle();
    plate.slice();
    let whole = plate.info().numbers.unwrap();

    let step = first(&plate.engine, SLICE);
    plate.set_step(step, "skip_empty", Value::Bool(true));
    plate.settle();
    plate.slice();

    let path = folder.0.join("skipped.goo");
    plate.save(&path);
    assert_eq!(PrintFile::open(&path).unwrap().layers(), 90);
    let info = plate.info();
    assert_eq!((info.layers, info.figures.len()), (100, 100));
    let repaired = RepairSum {
        specks: 0,
        joins: 0,
        skipped: 10,
        first: Some(40),
    };
    assert_eq!(info.repaired, repaired);
    let numbers = info.numbers.unwrap();
    assert!(numbers.time_s < whole.time_s, "{numbers:?} {whole:?}");
    assert_eq!(numbers.resin_ml, whole.resin_ml);
}

#[test]
fn changing_a_repair_makes_the_slice_out_of_date() {
    let folder = Folder::new("repairs");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    let step = first(&plate.engine, SLICE);
    let area = Value::Number {
        value: 0.05,
        unit: vulcan_graph::Unit::SquareMillimetre,
    };
    for (setting, value) in [
        ("remove_specks", area),
        ("join_gaps", Value::Int(2)),
        ("skip_empty", Value::Bool(true)),
    ] {
        plate.slice();
        plate.set_step(step, setting, value);
        plate.settle();
        assert_eq!(
            plate.out_of_date(),
            "the layer fixes were changed",
            "{setting}"
        );
    }
}

/// Two boxes side by side as one model, 10 and 4 millimetres high.
fn steps(folder: &Folder) -> Plate {
    let boxes = [
        (Vec3::ZERO, Vec3::new(5.0, 5.0, 10.0)),
        (Vec3::new(6.0, 0.0, 0.0), Vec3::new(10.0, 5.0, 4.0)),
    ];
    let mut plate = Plate::holding(folder, 2, &resin(""), &boxes);
    plate.slice();
    plate
}

#[test]
fn the_parts_before_and_after_a_layer_add_up_to_the_whole() {
    let folder = Folder::new("parts");
    let info = steps(&folder).info();
    let numbers = info.numbers.as_ref().unwrap();
    for layer in [0, 39, 99] {
        let [done, left] = info.parts(layer);
        let time_s = done.time_s.unwrap() + left.time_s.unwrap();
        assert!((time_s - numbers.time_s.unwrap()).abs() < 1e-9, "{layer}");
        let resin_ml = done.resin_ml + left.resin_ml;
        assert!((resin_ml - numbers.resin_ml).abs() < 1e-9, "{layer}");
    }
}

#[test]
fn a_column_cured_in_every_layer_is_white() {
    let folder = Folder::new("columns");
    let plate = steps(&folder);
    let all = plate.engine.all_layers(plate.plate).unwrap();
    let shares: BTreeSet<u8> = all.share.iter().copied().collect();
    // Dark beside the boxes, four tenths under the low one and white under the high one.
    assert_eq!(shares, BTreeSet::from([0, 102, 255]));
}

#[test]
fn a_resin_from_start_values_can_be_sliced() {
    let folder = Folder::new("start-values");
    for machine in Library::open(&folder.0).all(Kind::Machine) {
        let left = missing(Some(machine), &start_values(machine));
        assert!(left.is_empty(), "{} lacks {left:?}", machine.name);
    }
    let mut plate = Plate::new(&folder, 2, &start_values(&photon_p1_max()));
    plate.slice();
    assert_eq!(plate.info().cannot_save, None);
}

#[test]
fn all_missing_values_are_named_at_once() {
    let folder = Folder::new("all-missing");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    let step = first(&plate.engine, SLICE);
    for (setting, unit) in [
        ("exposure", Unit::Second),
        ("bottom_exposure", Unit::Second),
        ("normal_lift_1", Unit::Millimetre),
    ] {
        plate.set_step(step, setting, Value::Number { value: 0.0, unit });
    }
    plate.slice();
    let refusal = plate.info().cannot_save.unwrap();
    assert_eq!(
        plate.text(&refusal.why),
        "My grey has no exposure, bottom exposure, lift distance stage 1."
    );
    let setting = ParamName::new("exposure").unwrap();
    assert_eq!(refusal.fix.unwrap().act, FixAct::FillIn { setting });
}

#[test]
fn a_price_shows_only_for_a_priced_resin() {
    let folder = Folder::new("price");
    // 50 by 50 by 100 mm, on whole millimetres of a plate with pixels of 1 mm: 250 ml.
    let block = (Vec3::ZERO, Vec3::new(50.0, 50.0, 100.0));
    let mut plate = Plate::holding(&folder, 2, &resin(""), &[block]);
    plate.set_machine(&[("size", Value::Point3(DVec3::new(200.0, 200.0, 200.0)))]);
    let low = plate.engine.world_box(plate.model).unwrap().min;
    plate.move_box(75.0 - low.x);
    let place = scene::steps_of(plate.engine.session().editor().document(), plate.model)[1];
    let document = plate.engine.session().editor().document();
    let Some(&Value::Point3(at)) = document.object(place).unwrap().value(&name("move")) else {
        panic!("the box has no place");
    };
    plate.set_step(place, "move", Value::Point3(at + DVec3::Y * (75.0 - low.y)));
    let step = first(&plate.engine, SLICE);
    let layer = Value::Number {
        value: 0.125,
        unit: Unit::Millimetre,
    };
    plate.set_step(step, "layer_height", layer);
    let price = |value| Value::Number {
        value,
        unit: Unit::MoneyPerLitre,
    };
    plate.set_step(step, "price", price(40.0));
    plate.settle();
    plate.slice();
    assert_eq!(plate.info().numbers.unwrap().price, Some(10.0));

    plate.set_step(step, "price", price(0.0));
    assert_eq!(plate.info().numbers.unwrap().price, None);
}

/// A number of seconds, as a setting holds it.
fn seconds(value: f64) -> Value {
    Value::Number {
        value,
        unit: vulcan_graph::Unit::Second,
    }
}

impl Plate {
    /// A 10 mm box on fine pixels, lifted on a support under the middle of its underside.
    fn supported(folder: &Folder) -> Plate {
        let mut plate = Plate::fine(folder, &[CUBE]);
        let spot = Value::Spot {
            at: DVec3::new(5.0, 5.0, 0.0),
            facing: -DVec3::Z,
            origin: 0,
        };
        let model = Value::Ref(Some(plate.model));
        let ran = plate.run("support.place", &[("model", model), ("spot", spot)]);
        plate.finish(ran);
        plate
    }

    fn set_support_exposure(&mut self, value_s: f64) {
        let step = first(&self.engine, SLICE);
        self.set_step(step, "support_exposure", seconds(value_s));
        self.settle();
    }

    fn set_exposure_of(&mut self, model: ObjectId, value_s: f64) {
        self.run(
            "object.set",
            &[
                ("objects", Value::RefList(vec![model])),
                ("name", Value::Text("exposure".to_owned())),
                ("value", seconds(value_s)),
            ],
        );
        self.settle();
    }

    /// Makes the printer of the plate one that reads .ctb files.
    fn reads_ctb(&mut self) {
        self.set_machine(&[
            ("file_type", Value::Choice("ctb".to_owned())),
            ("file_ending", Value::Text("ctb".to_owned())),
        ]);
        self.settle();
    }

    /// Imports the box file once more and gives the new model.
    fn second_model(&mut self, folder: &Folder) -> ObjectId {
        let paths = Value::List(vec![Value::Path(folder.0.join("box.stl"))]);
        let import = self.run("file.import", &[("paths", paths)]);
        self.finish(import);
        let kind = KindId::parse(MODEL).unwrap();
        let document = self.engine.session().editor().document();
        let mut models = document.objects_of_kind(&kind).map(|model| model.id());
        models.find(|&model| model != self.model).unwrap()
    }

    /// Saves the slice as `name` and reads the file.
    fn saved(&mut self, folder: &Folder, name: &str) -> PrintFile {
        let path = folder.0.join(name);
        assert_eq!(self.save(&path), Some(JobState::Done));
        PrintFile::open(&path).unwrap()
    }
}

#[test]
fn a_second_time_changes_no_figure() {
    let folder = Folder::new("same-figures");
    let mut plate = Plate::supported(&folder);
    // The printer is then the built-in one again, whose files are tried.
    let printer = photon_p1_max();
    let pixels = ["pixels_x", "pixels_y"].map(|setting| {
        let value = printer.values[&ParamName::new(setting).unwrap()].clone();
        (setting, value)
    });
    plate.set_machine(&pixels);
    plate.settle();
    let sliced = |plate: &mut Plate| {
        plate.slice();
        let id = plate.plate;
        plate.engine.want_body(id, true);
        plate.pump_until(|engine| engine.body_state(id) == BodyState::Ready);
        let all_layers = plate.engine.all_layers(id).unwrap();
        let body = plate.engine.sliced_body(id).unwrap();
        (plate.info(), all_layers, body)
    };
    let (once, once_all, once_body) = sliced(&mut plate);

    plate.set_support_exposure(3.0);
    let (twice, twice_all, twice_body) = sliced(&mut plate);

    assert_eq!(once.exposures.len(), 1);
    assert_eq!(twice.exposures.len(), 2);
    assert!(once.tried);
    assert!(!twice.tried);
    assert_eq!(once.figures, twice.figures);
    assert_eq!(once.volume, twice.volume);
    assert_eq!(once_all, twice_all);
    let resin_ml = |info: &SliceInfo| info.numbers.as_ref().unwrap().resin_ml;
    assert_eq!(resin_ml(&once), resin_ml(&twice));
    assert!(once_body.cured == twice_body.cured, "the 3D bodies differ");
}

#[test]
fn supports_get_their_time_in_the_file() {
    for name in ["kit.ctb", "kit.pp1m"] {
        let folder = Folder::new(name);
        let mut plate = Plate::supported(&folder);
        if name.ends_with("ctb") {
            plate.reads_ctb();
        }
        let step = first(&plate.engine, SLICE);
        plate.set_step(step, "bottom_layers", Value::Int(3));
        plate.set_step(step, "transition_layers", Value::Int(2));
        plate.set_support_exposure(3.0);
        plate.slice();
        let info = plate.info();
        let model = plate.model;
        let lit = |seconds, models| ExposureOf {
            seconds,
            supports: true,
            models,
        };
        assert_eq!(
            info.exposures,
            [lit(2.0, vec![model]), lit(1.0, Vec::new())],
            "{name}"
        );
        assert_eq!(info.lost_times, []);

        let mut print = plate.saved(&folder, name);
        let split_from = print.settings().first_full_layer();
        assert_eq!(split_from, 5, "{name}");
        // The top layer holds the box alone, and no support reaches it. The box is the highest
        // 100 layers; below it are the supports and their raft.
        let alone = print.layer(print.layers() - 1).unwrap();
        let box_from = print.layers() - 100;
        assert!(box_from > split_from, "{name}: nothing under the box");
        for index in 0..print.layers() {
            let exposures = print.exposures(index).unwrap();
            if index < split_from {
                assert_eq!(exposures.len(), 1, "{name}: layer {index}");
                continue;
            }
            let whole = print.layer(index).unwrap();
            let expected = if index >= box_from {
                whole.where_dark(&alone)
            } else {
                whole.clone()
            };
            match &exposures[..] {
                [_, (added_s, later)] => {
                    assert_eq!(*added_s, 1.0);
                    assert!(*later == expected, "{name}: layer {index}");
                }
                // A file that lights a layer again leaves an empty picture out.
                [_] => assert_eq!(expected.lit_px(), 0, "{name}: layer {index}"),
                _ => panic!("{name}: layer {index} has {} exposures", exposures.len()),
            }
        }
        let under = print.exposures(split_from).unwrap();
        assert!(under[1].1.lit_px() > 0, "{name}: no support pixels");
    }
}

#[test]
fn new_times_keep_the_slice_until_their_order_changes() {
    let folder = Folder::new("new-times");
    let mut plate = Plate::supported(&folder);
    plate.reads_ctb();
    plate.set_support_exposure(3.0);
    plate.slice();
    let top = plate.info().layers - 1;
    let model = plate.model;
    plate.set_exposure_of(model, 2.0);

    plate.set_support_exposure(4.0);
    assert_eq!(plate.info().state, SliceState::Ready);
    let bottom_time = |plate: &Plate| plate.info().times[20].clone().unwrap();
    assert_eq!(bottom_time(&plate).added_s, [2.0]);
    let mut print = plate.saved(&folder, "kit.ctb");
    let times: Vec<f64> = print.exposures(20).unwrap().iter().map(|of| of.0).collect();
    assert_eq!(times, [2.0, 2.0]);
    assert!(top > 20);

    plate.set_support_exposure(1.0);
    assert_eq!(plate.out_of_date(), "the exposure times were changed");
    // The held layers show the times of the saved file, also when fewer are asked for now.
    plate.set_support_exposure(0.0);
    assert_eq!(plate.out_of_date(), "the exposure times were changed");
    assert_eq!(bottom_time(&plate).exposure_s, 2.0);
    assert_eq!(bottom_time(&plate).added_s, [2.0]);
}

#[test]
fn a_slice_out_of_date_shows_the_times_it_was_made_with() {
    for (name, sliced_s, then_s) in [("set", 0.0, 3.0), ("removed", 3.0, 0.0)] {
        let folder = Folder::new(name);
        let mut plate = Plate::supported(&folder);
        plate.reads_ctb();
        let step = first(&plate.engine, SLICE);
        for (setting, rest_s) in [("rest_before_lift", 1.0), ("rest_after_lift", 2.0)] {
            for prefix in ["bottom", "normal"] {
                plate.set_step(step, &format!("{prefix}_{setting}"), seconds(rest_s));
            }
        }
        plate.set_support_exposure(sliced_s);
        plate.slice();
        let shown = |plate: &Plate| {
            let info = plate.info();
            let time_s = info.numbers.unwrap().time_s.unwrap();
            (info.times, time_s, info.slice_exposures, info.slice_way)
        };
        let before = shown(&plate);

        plate.set_support_exposure(then_s);
        assert_eq!(plate.out_of_date(), "the exposure times were changed");

        assert_eq!(shown(&plate), before, "{name}");
    }
}

#[test]
fn skipped_layers_do_not_split_a_transition_layer() {
    let folder = Folder::new("split-skipped");
    let slabs = [
        (Vec3::ZERO, Vec3::new(5.0, 5.0, 0.1)),
        (Vec3::new(0.0, 0.0, 0.2), Vec3::new(5.0, 5.0, 1.0)),
    ];
    let mut plate = Plate::holding(&folder, 2, &resin(""), &slabs);
    plate.reads_ctb();
    let step = first(&plate.engine, SLICE);
    plate.set_step(step, "bottom_layers", Value::Int(2));
    plate.set_step(step, "transition_layers", Value::Int(2));
    plate.set_step(step, "skip_empty", Value::Bool(true));
    let second = plate.second_model(&folder);
    plate.set_exposure_of(second, 3.0);
    plate.slice();

    // Layer 4 of the plate is the first above the transition, and layer 3 of the file.
    assert_eq!(plate.layer(4).later, []);
    assert_eq!(plate.layer(5).later.len(), 1);
    let mut print = plate.saved(&folder, "kit.ctb");
    assert_eq!(print.layers(), 9);
    let counts: Vec<usize> = (0..6)
        .map(|index| print.exposures(index).unwrap().len())
        .collect();
    assert_eq!(counts, [1, 1, 1, 1, 2, 2]);
}

/// The grey of each pixel, row by row.
fn greys_of(runs: &LayerRuns) -> Vec<u8> {
    runs.runs()
        .flat_map(|run| std::iter::repeat_n(run.grey, run.length as usize))
        .collect()
}

#[test]
fn less_time_is_drawn_darker() {
    let folder = Folder::new("darker");
    let mut plate = Plate::supported(&folder);
    plate.set_machine(&[
        ("file_type", Value::Choice("anycubic".to_owned())),
        ("file_version", Value::Choice("516".to_owned())),
        ("file_ending", Value::Text("pwmx".to_owned())),
    ]);
    let step = first(&plate.engine, SLICE);
    plate.set_step(step, "exposure", seconds(3.0));
    plate.set_step(step, "bottom_layers", Value::Int(3));
    plate.set_step(step, "transition_layers", Value::Int(2));
    plate.set_step(step, "half_grey", Value::Int(190));
    plate.set_support_exposure(1.5);
    let sliced = |plate: &mut Plate, name: &str| {
        plate.slice();
        let id = plate.plate;
        plate.engine.want_body(id, true);
        plate.pump_until(|engine| engine.body_state(id) == BodyState::Ready);
        let body = plate.engine.sliced_body(id).unwrap();
        (plate.info(), body, plate.saved(&folder, name))
    };
    // This printer gives every part one time unless told otherwise.
    let (once, once_body, mut once_file) = sliced(&mut plate, "once.pwmx");

    plate.set_machine(&[("times_in_layer", Value::Choice("grey".to_owned()))]);
    plate.settle();
    let (darker, darker_body, mut darker_file) = sliced(&mut plate, "darker.pwmx");

    let model = plate.model;
    let lit = |seconds, models| ExposureOf {
        seconds,
        supports: true,
        models,
    };
    assert_eq!(once.lost_times, []);
    // The grey 187 gives 3 s * (187 / 255) ^ (1 / p), with p the power of 190.
    let shorter_s = darker.exposures[1].seconds;
    assert!((shorter_s - 1.44).abs() < 0.01, "{shorter_s}");
    assert_eq!(
        darker.exposures,
        [lit(3.0, vec![model]), lit(shorter_s, Vec::new())]
    );
    assert_eq!(darker.lost_times, []);
    assert!(once_body.cured == darker_body.cured, "the 3D bodies differ");

    let split_from = darker_file.settings().first_full_layer();
    assert_eq!(split_from, 5);
    assert_eq!(darker_file.layers(), once_file.layers());
    // The box is the highest 100 layers; below it are the supports and their raft.
    let box_from = darker_file.layers() - 100;
    assert!(box_from > split_from, "nothing under the box");
    for index in 0..darker_file.layers() {
        let exposures = darker_file.exposures(index).unwrap();
        assert_eq!(exposures.len(), 1, "layer {index}");
        let time = darker.times[index as usize].clone().unwrap();
        assert!(time.added_s.is_empty(), "layer {index}");
        if index >= split_from {
            assert_eq!(
                (exposures[0].0, time.exposure_s),
                (3.0, 3.0),
                "layer {index}"
            );
        }
        let drawn = greys_of(&exposures[0].1);
        let plain = greys_of(&once_file.layer(index).unwrap());
        if index < split_from || index == darker_file.layers() - 1 {
            assert!(drawn == plain, "layer {index}");
        } else if index < box_from {
            // Supports alone: 187 is the grey of the file nearest to 190.
            for (&drawn, &plain) in drawn.iter().zip(&plain) {
                match plain {
                    0 => assert_eq!(drawn, 0, "layer {index}"),
                    255 => assert_eq!(drawn, 187, "layer {index}"),
                    _ => assert!(drawn > 0 && drawn <= plain, "layer {index}"),
                }
            }
            assert!(drawn.contains(&187), "layer {index}: no full support pixel");
        }
    }

    // Supports with more time than the model: they stay as they are and the model is darker.
    plate.set_step(step, "exposure", seconds(1.5));
    plate.set_support_exposure(3.0);
    let (longer, _, mut longer_file) = sliced(&mut plate, "longer.pwmx");
    assert_eq!(
        longer.exposures,
        [lit(3.0, vec![model]), {
            let mut shorter = lit(shorter_s, vec![model]);
            shorter.supports = false;
            shorter
        }]
    );
    // The top layer holds the box alone, and the box is a prism.
    let alone = greys_of(&once_file.layer(once_file.layers() - 1).unwrap());
    let under = greys_of(&once_file.layer(box_from - 1).unwrap());
    let meet = greys_of(&once_file.layer(box_from).unwrap());
    // Where a support reaches up to the box and into its lowest layer.
    let met = |at: usize| alone[at] == 255 && under[at] == 255 && meet[at] == 255;
    assert!((0..meet.len()).any(met), "no support meets the model");
    for index in [box_from - 1, box_from] {
        let drawn = greys_of(&longer_file.exposures(index).unwrap()[0].1);
        let plain = greys_of(&once_file.layer(index).unwrap());
        for (at, (&drawn, &plain)) in drawn.iter().zip(&plain).enumerate() {
            let model = index == box_from && alone[at] == 255;
            if model {
                assert_eq!(drawn, 187, "layer {index}");
            } else if plain == 255 && alone[at] == 0 || index < box_from {
                assert_eq!(drawn, plain, "layer {index}");
            }
        }
    }
}

#[test]
fn times_are_those_of_the_greys_the_file_holds() {
    let folder = Folder::new("held-greys");
    let mut plate = Plate::supported(&folder);
    plate.set_machine(&[
        ("file_type", Value::Choice("anycubic".to_owned())),
        ("file_version", Value::Choice("1".to_owned())),
        ("file_ending", Value::Text("pws".to_owned())),
    ]);
    let step = first(&plate.engine, SLICE);
    plate.set_step(step, "exposure", seconds(3.0));
    plate.set_step(step, "bottom_layers", Value::Int(3));
    plate.set_step(step, "transition_layers", Value::Int(2));
    plate.slice();
    plate.saved(&folder, "once.pws");

    plate.set_machine(&[("times_in_layer", Value::Choice("grey".to_owned()))]);
    plate.set_support_exposure(1.5);
    plate.settle();
    plate.slice();
    // The grey that gives half the time is 202, and the nearest the file holds is 191, which
    // gives 3 s * (191 / 255) ^ 2.975.
    let exposures = plate.info().exposures;
    assert_eq!(exposures.len(), 2);
    assert!(
        (exposures[1].seconds - 1.27).abs() < 0.01,
        "{}",
        exposures[1].seconds
    );

    // The file has no grey between full white and the one for 2.9 s, so all is lit for 3 s, and
    // the file is the one of a print with one time.
    plate.set_support_exposure(2.9);
    plate.settle();
    plate.slice();
    let exposures = plate.info().exposures;
    assert_eq!(exposures.len(), 1);
    assert_eq!(exposures[0].seconds, 3.0);
    plate.saved(&folder, "merged.pws");
    let read = |name: &str| fs::read(folder.0.join(name)).unwrap();
    assert!(read("once.pws") == read("merged.pws"), "the files differ");
    let support = ParamName::new("support_exposure").unwrap();
    let info = plate.info();
    assert!(info.supports_same);
    assert_eq!(info.same_times, []);
    assert!(info.left_out.contains(&support), "{:?}", info.left_out);

    plate.set_support_exposure(0.0);
    let other = plate.second_model(&folder);
    plate.set_exposure_of(other, 2.9);
    let info = plate.info();
    assert!(!info.supports_same);
    assert_eq!(info.same_times, [other]);
    assert_eq!(info.lost_times, []);
    assert!(!info.left_out.contains(&support));

    plate.set_exposure_of(other, 1.5);
    assert_eq!(plate.info().same_times, []);
}

#[test]
fn two_models_get_their_own_times() {
    let folder = Folder::new("two-times");
    let mut plate = Plate::fine(&folder, &[CUBE]);
    plate.reads_ctb();
    let (one, other) = (plate.model, plate.second_model(&folder));
    plate.set_exposure_of(other, 3.0);
    plate.slice();
    let info = plate.info();
    let lit = |seconds, models| ExposureOf {
        seconds,
        supports: false,
        models,
    };
    assert_eq!(
        info.exposures,
        [lit(2.0, vec![one, other]), lit(1.0, vec![other])]
    );
    let mut print = plate.saved(&folder, "kit.ctb");
    let exposures = print.exposures(50).unwrap();
    let [(first_s, whole), (added_s, later)] = &exposures[..] else {
        panic!("the layer has {} exposures", exposures.len());
    };
    assert_eq!((*first_s, *added_s), (2.0, 1.0));
    // Of the two boxes of one size, the later picture holds one.
    let share = later.area_px() / whole.area_px();
    assert!((0.48..0.52).contains(&share), "{share}");
    assert_eq!(whole.brightest(later), *whole);

    // A printer that gives every part one time leaves the other model the resin's.
    plate.set_machine(&[("times_in_layer", Value::Choice("one".to_owned()))]);
    plate.settle();
    let info = plate.info();
    assert_eq!(info.way, TimesWay::One);
    assert_eq!(info.lost_times, [other]);
    assert_eq!(info.exposures, [lit(2.0, vec![one, other])]);
}

#[test]
fn the_supports_time_is_kept_before_a_model_listed_ahead_of_them() {
    let folder = Folder::new("supports-first");
    let mut plate = Plate::fine(&folder, &[CUBE]);
    let (one, other) = (plate.model, plate.second_model(&folder));
    let spot = Value::Spot {
        at: DVec3::new(5.0, 5.0, 0.0),
        facing: -DVec3::Z,
        origin: 0,
    };
    let model = Value::Ref(Some(other));
    let ran = plate.run("support.place", &[("model", model), ("spot", spot)]);
    plate.finish(ran);
    plate.set_support_exposure(3.0);
    plate.set_exposure_of(one, 4.0);
    plate.slice();

    let info = plate.info();
    let lit = |seconds, models| ExposureOf {
        seconds,
        supports: true,
        models,
    };
    assert_eq!(
        info.exposures,
        [lit(2.0, vec![one, other]), lit(1.0, Vec::new())]
    );
    assert_eq!(info.lost_times, [one]);
    let mut print = plate.saved(&folder, "kit.pp1m");
    let split_from = print.settings().first_full_layer();
    let exposures = print.exposures(split_from).unwrap();
    let [_, (added_s, later)] = &exposures[..] else {
        panic!("the layer has {} exposures", exposures.len());
    };
    assert_eq!(*added_s, 1.0);
    assert!(later.lit_px() > 0, "no support pixels");
}

#[test]
fn a_plate_of_the_halot_x1_is_saved_in_pairs_of_pixels_and_read_back() {
    let folder = Folder::new("halot-x1");
    let mut plate = Plate::new(&folder, 2, &resin(""));
    let id = Value::Ref(Some(plate.plate));
    let name = Value::Text("Creality Halot X1".to_owned());
    plate.run("plate.set_machine", &[("plate", id), ("name", name)]);
    plate.settle();
    plate.slice();

    let mut print = plate.saved(&folder, "x1.cxdlpv4");

    assert_eq!(
        print.settings().file.format,
        Format::CxdlpV4 { pairs: true }
    );
    assert_eq!(print.settings().machine, "HALOT-X1");
    assert_eq!(print.settings().screen.pixels, [15120, 6230]);
    assert_eq!(print.layers(), 100);
    assert!(print.layer(0).unwrap().runs().next().is_some());

    // A resin read from the file names the printer the file was written for.
    let path = Value::Path(folder.0.join("x1.cxdlpv4"));
    let from = Value::Text("From X1".to_owned());
    plate.run("profile.import", &[("path", path), ("name", from)]);
    let library = plate.engine.library();
    let read = library.get(Kind::Resin, "From X1").unwrap();
    assert_eq!(
        read.values.get(&ParamName::new("machine").unwrap()),
        Some(&Value::Text("Creality Halot X1".to_owned()))
    );
}
