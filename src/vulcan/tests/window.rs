// SPDX-License-Identifier: AGPL-3.0-only
//! The session of the tests, done in the window with a mouse and keys, against the same session
//! run as commands.

mod common;

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use vulcan_cmd::control::json::request_from_json;
use vulcan_cmd::control::server::{RemoteServer, RemoteServerError};
use vulcan_cmd::control::{
    ControlAnswer, ControlHandle, ControlInfo, ControlRequest, KeysAction, MouseAction,
    MouseButton, Place,
};
use vulcan_cmd::{IssueKind, JobState, Key, KeyChord, Modifiers};
use vulcan_ui::{AppDirs, FileDialogs, FileKind, PendingPick, ShellApp, ShellConfig};

use crate::common::{Folder, assert_corners, write_box, write_stl};

/// A remote server that hands the window's control calls to the test.
struct Server(Arc<Mutex<Option<ControlHandle>>>);

impl RemoteServer for Server {
    fn new_key(&self) -> Result<String, RemoteServerError> {
        Ok("key".to_owned())
    }

    fn start(&mut self, _key: &str, calls: ControlHandle) -> Result<SocketAddr, RemoteServerError> {
        *self.0.lock().unwrap() = Some(calls);
        Ok(SocketAddr::from(([127, 0, 0, 1], 47640)))
    }

    fn stop(&mut self) {}

    fn last_call(&self) -> Option<Instant> {
        None
    }
}

/// File pickers that answer with the next of the paths the test has queued.
#[derive(Clone, Default)]
struct Picks(Arc<Mutex<VecDeque<Vec<PathBuf>>>>);

impl Picks {
    fn queue(&self, paths: &[&Path]) {
        let paths = paths.iter().map(|path| path.to_path_buf()).collect();
        self.0.lock().unwrap().push_back(paths);
    }

    fn next(&self) -> Vec<PathBuf> {
        self.0
            .lock()
            .unwrap()
            .pop_front()
            .expect("a path is queued")
    }

    fn one(&self) -> PendingPick {
        PendingPick::answered(self.next().pop())
    }
}

impl FileDialogs for Picks {
    fn pick_open(&self, _title: &str, _kinds: &[FileKind]) -> PendingPick {
        self.one()
    }

    fn pick_open_many(&self, _title: &str, _kinds: &[FileKind]) -> PendingPick<Vec<PathBuf>> {
        PendingPick::answered(Some(self.next()))
    }

    fn pick_save(&self, _title: &str, _kinds: &[FileKind], _name: &str) -> PendingPick {
        self.one()
    }
}

fn frames(harness: &mut Harness<'static, ShellApp>) {
    for _ in 0..4 {
        harness.step();
    }
}

/// What the project holds: each object's id, kind and settings, without where its node stands in
/// the graph, and the step each model shows.
#[derive(Debug, PartialEq)]
struct Held {
    objects: Vec<(u64, String, BTreeMap<String, vulcan_cmd::Value>)>,
    shown: Vec<(u64, u64)>,
    modified: bool,
}

/// The window of the program under test, over folders of its own.
struct Window {
    harness: Harness<'static, ShellApp>,
    control: ControlHandle,
    picks: Picks,
}

impl Window {
    /// Opens the window and turns outside control on in the settings, which gives the test the
    /// way in that simulates the mouse and keys.
    fn open(folder: &Path) -> Window {
        let calls = Arc::new(Mutex::new(None));
        let picks = Picks::default();
        let dirs = AppDirs {
            config: folder.join("config"),
            data: folder.join("data"),
        };
        let config = ShellConfig::new(dirs)
            .with_file_dialogs(Box::new(picks.clone()))
            .with_remote_server(Box::new(Server(Arc::clone(&calls))));
        let app = ShellApp::new(config).unwrap();
        let mut harness = Harness::builder()
            .with_size([1280.0, 800.0])
            .build_ui_state(
                |ui, app: &mut ShellApp| {
                    app.logic(ui.ctx());
                    app.frame(ui);
                },
                app,
            );
        frames(&mut harness);
        harness.get_by_label("Edit").click();
        frames(&mut harness);
        // The menu entry comes before the panel tab of the same name.
        let entry = harness.get_all_by_label("Preferences").next();
        entry.expect("the Edit menu has Settings").click();
        frames(&mut harness);
        harness.get_by_label("Outside control").click();
        frames(&mut harness);
        harness.get_by_label("Allow outside control").click();
        frames(&mut harness);
        let control = calls.lock().unwrap().take().expect("the server started");
        let mut window = Window {
            harness,
            control,
            picks,
        };
        window.press("Escape");
        window
    }

    /// Sends `request` as a program outside the window does and waits for the answer.
    fn call(&mut self, request: ControlRequest) -> ControlAnswer {
        let answer = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&answer);
        let sent = format!("{request:?}");
        self.control
            .send(request, move |reply| *kept.lock().unwrap() = Some(reply));
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.harness.step();
            if let Some(reply) = answer.lock().unwrap().take() {
                return reply.unwrap_or_else(|error| panic!("{sent}: {error:?}"));
            }
            assert!(Instant::now() < deadline, "{sent} was not answered");
        }
    }

    /// Waits until no job runs and every step is done, then draws what that changed.
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            frames(&mut self.harness);
            let ControlAnswer::Jobs(jobs, _) = self.call(ControlRequest::ListJobs) else {
                panic!("the jobs are listed");
            };
            let failed = jobs
                .iter()
                .find(|job| matches!(job.state, JobState::Failed(_)));
            assert!(failed.is_none(), "{failed:?}");
            if !jobs.iter().any(|job| job.state == JobState::Running) {
                break;
            }
            assert!(Instant::now() < deadline, "a job did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        // One wait ends at its limit whether or not the steps are ready.
        while !matches!(
            self.run_tool("wait", json!({ "until": "steps_ready", "limit_s": 1 })),
            ControlAnswer::Waited { reached: true }
        ) {
            assert!(Instant::now() < deadline, "the steps were not worked out");
        }
        frames(&mut self.harness);
    }

    /// Calls the tool `name` of outside control.
    fn run_tool(&mut self, name: &str, arguments: Value) -> ControlAnswer {
        self.call(request_from_json(name, &arguments).unwrap())
    }

    fn controls(&mut self) -> Vec<ControlInfo> {
        let ControlAnswer::Controls(controls) = self.call(ControlRequest::ListControls) else {
            panic!("the controls are listed");
        };
        controls
    }

    /// The middle of each control named `name`, from the top down. Panels are left out.
    fn places(&mut self, name: &str) -> Vec<[f64; 2]> {
        let controls = self.controls();
        let named = controls
            .iter()
            .filter(|control| control.name == name && control.kind != "panel");
        named
            .map(|control| {
                let [left, top, width, height] = control.rect;
                [left + width / 2.0, top + height / 2.0]
            })
            .collect()
    }

    fn mouse(&mut self, action: MouseAction, modifiers: Modifiers) {
        self.call(ControlRequest::Mouse { action, modifiers });
        self.settle();
    }

    /// Clicks the one control named `name`.
    fn click(&mut self, name: &str) {
        let place = Place::Control(name.to_owned());
        let click = MouseAction::Click(place, MouseButton::Primary);
        self.mouse(click, Modifiers::default());
    }

    /// Clicks at `at` with `button`.
    fn click_at(&mut self, at: [f64; 2], button: MouseButton) {
        self.mouse(
            MouseAction::Click(Place::At(at), button),
            Modifiers::default(),
        );
    }

    /// Clicks the topmost control named `name`.
    fn click_first(&mut self, name: &str) {
        let at = self.places(name)[0];
        self.click_at(at, MouseButton::Primary);
    }

    fn drag(&mut self, points: Vec<[f64; 2]>) {
        let button = MouseButton::Primary;
        self.mouse(MouseAction::Drag { points, button }, Modifiers::default());
    }

    fn press(&mut self, chord: &str) {
        let chord = KeyChord::parse(chord).unwrap();
        self.call(ControlRequest::Keys(KeysAction::Press(chord)));
        self.settle();
    }

    /// Renames the selected object with the rename key.
    fn rename(&mut self, name: &str) {
        let key = KeyChord::new(Key::Function(2), Modifiers::default()).unwrap();
        self.call(ControlRequest::Keys(KeysAction::Press(key)));
        self.settle();
        self.type_text(name);
        self.click("OK");
    }

    fn type_text(&mut self, text: &str) {
        let text = KeysAction::Type(text.to_owned());
        self.call(ControlRequest::Keys(text));
        self.settle();
    }

    fn held(&mut self) -> Held {
        let ControlAnswer::Project(state) = self.run_tool("read_project", json!({})) else {
            panic!("the project is read");
        };
        let objects = state.objects.iter().map(|object| {
            let values = object.values().iter();
            let values = values
                .filter(|(name, _)| name.as_str() != "node")
                .map(|(name, value)| (name.as_str().to_owned(), value.clone()));
            let kind = object.kind().to_string();
            (object.id().raw(), kind, values.collect())
        });
        let shown = state.shown.iter();
        Held {
            objects: objects.collect(),
            shown: shown
                .map(|(model, step)| (model.raw(), step.raw()))
                .collect(),
            modified: state.project.modified,
        }
    }

    /// Where the node of the object `id` was put in the graph; empty while the layout places it.
    fn node(&mut self, id: u64) -> vulcan_cmd::Value {
        let ControlAnswer::Project(state) = self.run_tool("read_project", json!({})) else {
            panic!("the project is read");
        };
        let object = state.objects.iter().find(|object| object.id().raw() == id);
        let values = object.expect("the object is there").values().iter();
        let mut node = values.filter(|(name, _)| name.as_str() == "node");
        node.next().expect("a node setting").1.clone()
    }
}

/// The corners of a 10 mm box without its face at x = 10.
fn open_box() -> String {
    let corner = |index: usize| [index & 1, index >> 1 & 1, index >> 2].map(|bit| bit * 10);
    // Each face as its corners, anticlockwise seen from outside.
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
    ];
    let mut text = String::from("solid box\n");
    for [a, b, c, d] in faces {
        for triangle in [[a, b, c], [a, c, d]] {
            text.push_str("facet normal 0 0 0\nouter loop\n");
            for [x, y, z] in triangle.map(corner) {
                text.push_str(&format!("vertex {x} {y} {z}\n"));
            }
            text.push_str("endloop\nendfacet\n");
        }
    }
    text.push_str("endsolid box\n");
    text
}

impl Window {
    /// Clicks the lowest control named `name`.
    fn click_last(&mut self, name: &str) {
        let at = *self.places(name).last().expect(name);
        self.click_at(at, MouseButton::Primary);
    }

    /// Clicks the leftmost control named `name`.
    fn click_leftmost(&mut self, name: &str) {
        let places = self.places(name);
        let at = places.into_iter().min_by(|a, b| a[0].total_cmp(&b[0]));
        self.click_at(at.expect(name), MouseButton::Primary);
    }

    /// Imports the machine of the file `machine`, named Small, picks it, and picks a new resin
    /// with every value a print needs.
    fn set_up_printer(&mut self, machine: &Path) {
        self.click("Edit");
        self.click("Profiles…");
        self.picks.queue(&[machine]);
        self.click_leftmost("Import…");
        self.press("Escape");
        self.click("Printer");
        self.click_last("Small");

        self.click("Resin");
        self.click("New resin");
        // Enter in the name field creates the resin.
        self.enter("Name", "Grey");
        self.enter("Layer height", "0.05");
        self.enter("Exposure", "2.5");
        self.enter("Bottom exposure", "30");
        self.enter("Find a setting", "lift");
        for name in ["Bottom lift", "Lift"] {
            self.enter(&format!("{name} distance stage 1"), "6");
            self.enter(&format!("{name} speed stage 1"), "1");
        }
        self.enter("Find a setting", "return speed");
        self.enter("Bottom return speed stage 1", "1");
        self.enter("Return speed stage 1", "1");
        self.click_last("Save");
        self.press("Escape");
        self.click("Resin");
        self.click_last("Grey");
    }

    /// Types `text` in place of what the field named `name` holds.
    fn enter(&mut self, name: &str, text: &str) {
        let controls = self.controls();
        let field = controls
            .iter()
            .find(|control| control.name == name && control.kind != "label");
        let [left, top, width, height] = field.expect(name).rect;
        self.click_at(
            [left + width / 2.0, top + height / 2.0],
            MouseButton::Primary,
        );
        self.press("Mod+A");
        self.type_text(text);
        self.press("Enter");
    }
}

#[test]
fn from_a_file_to_a_saved_print_file() {
    let folder = Folder::new("print");
    // A machine with few pixels, so a slice takes little time.
    let machine = folder.file("small.json");
    let text = json!({
        "vulcan": "machine",
        "version": 1,
        "name": "Small",
        "values": {
            "size": [60, 40, 20], "pixels_x": 600, "pixels_y": 400,
            "print_name": "Small", "file_type": "pwsz", "file_ending": "pp1m",
        },
    });
    std::fs::write(&machine, text.to_string()).unwrap();
    let part = folder.file("box.stl");
    std::fs::write(&part, open_box()).unwrap();
    let saved = folder.file("box.pp1m");

    let mut window = Window::open(&folder.file("data"));
    window.set_up_printer(&machine);

    window.picks.queue(&[&part]);
    window.click_last("Import…");
    window.press("Enter");

    // Slicing the open box closes gaps, and their fix leads to the layer.
    window.press("Mod+R");
    window.click_first("Go to");
    assert!(!window.places("Slice settings").is_empty());
    window.press("Mod+1");
    window.click_first("Repair");

    // Lay the box on a face, make two more of it and arrange the three.
    window.press("F");
    let ControlAnswer::Found(found) =
        window.run_tool("find_point", json!({ "world": [30, 20, 10] }))
    else {
        panic!("the point is found");
    };
    window.click_at(found.at.expect("the box shows"), MouseButton::Primary);
    window.press("Mod+D");
    window.type_text("2");
    window.press("Enter");
    window.press("A");
    window.press("Mod+R");

    let ControlAnswer::Slice(slice, ..) = window.run_tool("read_slice", json!({})) else {
        panic!("the slice is read");
    };
    assert_eq!(slice.layers, 200);
    let ml = slice.numbers.expect("the plate is sliced").resin_ml;
    assert!((ml - 3.0).abs() < 0.03, "{ml}");

    window.press("Mod+3");
    window.press("PageUp");
    window.enter("Exposure", "3.5");
    window.picks.queue(&[&saved]);
    window.press("Mod+Shift+E");

    // The file holds the new exposure.
    window.click("Edit");
    window.click("Profiles…");
    window.picks.queue(&[&saved]);
    window.click_leftmost("Import…");
    let ControlAnswer::Profiles { resins, .. } = window.run_tool("read_profiles", json!({})) else {
        panic!("the profiles are read");
    };
    let read = resins.iter().find(|resin| resin.name != "Grey");
    let values = read.expect("the print file gives a resin").values.iter();
    let exposure = values
        .filter(|(name, _)| name.as_str() == "exposure")
        .map(|(_, value)| value)
        .next();
    assert!(
        matches!(exposure, Some(&vulcan_cmd::Value::Number { value, .. }) if value == 3.5),
        "{exposure:?}"
    );
}

#[test]
fn the_same_session_with_mouse_and_keys_gives_an_equal_project() {
    let folder = Folder::new("window");
    let (first, second) = (folder.file("first.stl"), folder.file("second.stl"));
    write_stl(&first, common::FIRST);
    write_stl(&second, common::SECOND);
    let saved = folder.file("kit.vulcan");
    let export = folder.file("kit.stl");
    let command = Modifiers {
        command: true,
        ..Modifiers::default()
    };

    // The session as commands, which is what the mouse and keys must arrive at.
    let mut commands = Window::open(&folder.file("commands"));
    for (command, params) in common::session(&first, &second) {
        commands.run_tool(
            "run_command",
            json!({ "command": command, "params": params }),
        );
        commands.settle();
    }
    let wanted = commands.held();
    let records = common::records();
    let records = records.as_array().unwrap().iter();
    let records: Vec<_> = records
        .map(|record| {
            (
                record["id"].as_u64().unwrap(),
                record["kind"].as_str().unwrap(),
            )
        })
        .collect();
    let made: Vec<_> = wanted
        .objects
        .iter()
        .map(|(id, kind, _)| (*id, kind.as_str()))
        .collect();
    assert_eq!(made, records);

    let mut window = Window::open(&folder.file("window"));
    // Import, from the right-click menu of the empty 3D view.
    window.picks.queue(&[&first, &second]);
    let [x, y] = window.places("Open project…")[0];
    window.click_at([x, y + 80.0], MouseButton::Secondary);
    // The menu's entry comes after the empty view's button of the same name.
    let entry = *window.places("Import…").last().unwrap();
    window.click_at(entry, MouseButton::Primary);
    // The two files state no unit.
    window.press("Enter");

    // Group: both rows of the object list, then the shortcut and the rename key.
    window.click_first("first");
    let row = Place::At(window.places("second")[0]);
    window.mouse(MouseAction::Click(row, MouseButton::Primary), command);
    window.press("Mod+G");
    window.rename("Pair");

    // Add a step, then turn the two placing steps by a quarter each, typing degrees.
    window.click_first("first");
    window.click("Add step");
    let entry = *window.places("Place").last().unwrap();
    window.click_at(entry, MouseButton::Primary);
    for (row, field) in [(0, "Rotate X"), (1, "Rotate Z")] {
        let at = window.places("Place")[row];
        window.click_at(at, MouseButton::Primary);
        window.click(field);
        window.type_text("90");
        window.press("Enter");
    }

    // The graph, and into the first model's steps with a double click on its node.
    // The lists that name the models and steps too are closed, so a name means a node, and the
    // window is tall enough for the steps to lie in the dock.
    let toggle_lists = |window: &mut Window| {
        for command in ["layout.toggle_objects", "layout.toggle_steps"] {
            window.run_tool("run_command", json!({ "command": command }));
        }
    };
    toggle_lists(&mut window);
    window.harness.set_size([1600.0, 2400.0].into());
    window.click("Graph");
    let model = Place::Control("first".to_owned());
    let double = MouseAction::DoubleClick(model, MouseButton::Primary);
    window.mouse(double, Modifiers::default());
    window.until("the steps of the model are laid out", |window| {
        window.places("Place").len() > 1 && !window.places("Output of Import").is_empty()
    });

    // Dropping the step added last on the wire behind the import moves it there.
    let added = window.places("Place")[1];
    let below_import = window.places("Output of Import")[0][1] + 14.0;
    window.drag(vec![added, [added[0], below_import]]);
    window.click("Tidy");
    let moved = window.places("Place")[0];
    window.click_at(moved, MouseButton::Secondary);
    window.click("Show this step");

    // Two marked nodes move together.
    // The history names the step too, before its node.
    let import = *window.places("Import").last().unwrap();
    for at in [import, window.places("Place")[1]] {
        let click = MouseAction::Click(Place::At(at), MouseButton::Primary);
        window.mouse(click, command);
    }
    window.drag(vec![import, [import[0] - 90.0, import[1]]]);
    for (step, x, y) in [(3, -90.0, 0.0), (4, -90.0, 116.0)] {
        let at = [x, y].map(vulcan_cmd::Value::number);
        assert_eq!(window.node(step), vulcan_cmd::Value::List(at.to_vec()));
    }

    // Back to the lists: rename, step back in the history, rename the other.
    toggle_lists(&mut window);
    window.harness.set_size([1280.0, 800.0].into());
    window.click_first("first");
    window.rename("Left");
    window.click("History");
    // The history is longer than its panel, and shows the current entry without a scroll.
    let before_rename = *window.places("Move nodes").last().unwrap();
    window.click_at(before_rename, MouseButton::Primary);
    window.click("Objects");
    window.click_first("second");
    window.rename("Right");

    let mut done = window.held();
    assert_eq!(done.objects, wanted.objects);
    assert_eq!(done.shown, wanted.shown);

    // Save, start anew and open again.
    window.picks.queue(&[&saved]);
    window.press("Mod+S");
    window.press("Mod+N");
    window.picks.queue(&[&saved]);
    window.press("Mod+O");
    done.modified = false;
    assert_eq!(window.held(), done);

    window.picks.queue(&[&export]);
    window.press("Mod+E");
    assert_corners(&export, common::exported(common::FIRST));

    // Leaving a changed project asks first.
    window.click("Hide Right");
    let changed = window.held();
    assert!(changed.modified);
    window.press("Mod+N");
    window.click("Cancel");
    assert_eq!(window.held(), changed);
    window.press("Mod+N");
    window.click("Don't save");
    assert_eq!(
        window.held().objects.len(),
        2,
        "only the plate and its Slice step are left"
    );
}

/// A 40 mm table on one leg, with a pin that hangs from it near a corner, as an ASCII STL.
fn table_with_a_pin() -> String {
    let mut faces: Vec<[[f64; 3]; 3]> = Vec::new();
    for (min, max) in [
        ([0.0, 0.0, 10.0], [40.0, 40.0, 13.0]),
        ([17.0, 17.0, 0.0], [23.0, 23.0, 10.5]),
    ] {
        let corner = |index: usize| [0, 1, 2].map(|axis| [min, max][index >> axis & 1][axis]);
        for [a, b, c, d] in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            faces.push([a, b, c].map(corner));
            faces.push([a, c, d].map(corner));
        }
    }
    let tip = [1.0, 1.0, 8.0];
    let [a, b, c, d] = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]].map(|[x, y]| [x, y, 10.5]);
    faces.extend([
        [tip, b, a],
        [tip, c, b],
        [tip, d, c],
        [tip, a, d],
        [a, b, c],
        [a, c, d],
    ]);
    let mut text = String::from("solid table\n");
    for face in faces {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for [x, y, z] in face {
            text.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        text.push_str("endloop\nendfacet\n");
    }
    text.push_str("endsolid table\n");
    text
}

/// Where a tip is and where the trunk under it rests.
type Ends = ([f64; 3], [f64; 3]);

impl Window {
    /// What the supports of `model` are, with where each tip and the foot under it is, and
    /// how each hand edit fared.
    fn supports(&mut self, model: u64) -> (usize, Vec<Ends>, String) {
        let arguments = json!({ "model": model, "with_tips": true });
        let ControlAnswer::Supports(supports) = self.run_tool("read_supports", arguments) else {
            panic!("the supports are read");
        };
        let tips = supports.tips.expect("the tips were asked for");
        let ends = tips
            .iter()
            .map(|tip| (tip.at.to_array(), tip.foot.to_array()));
        (
            supports.supports,
            ends.collect(),
            format!("{:?}", supports.edits),
        )
    }

    /// Where the islands of `model` are, once its layers are checked.
    fn islands(&mut self, model: u64) -> Vec<[f64; 3]> {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            let answer = self.run_tool("read_issues", json!({}));
            let ControlAnswer::Issues(found, ..) = answer else {
                panic!("the issues are read");
            };
            if format!("{:?}", found.state) == "Ready" {
                return found
                    .issues
                    .iter()
                    .filter(|issue| issue.kind == IssueKind::Island)
                    .filter(|issue| issue.model.is_some_and(|on| on.raw() == model))
                    .map(|island| island.at.to_array())
                    .collect();
            }
            assert!(Instant::now() < deadline, "the layers were not checked");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// How long the run that made the result of `model` at `step` took, in milliseconds.
    fn time_ms(&mut self, model: u64, step: u64) -> Option<f64> {
        let arguments = json!({ "model": model, "step": step });
        let ControlAnswer::Result(result) = self.run_tool("read_result", arguments) else {
            panic!("the result is read");
        };
        result.time_ms
    }

    /// Where the view shows the world point `at`.
    fn on_screen(&mut self, at: [f64; 3]) -> [f64; 2] {
        let answer = self.run_tool("find_point", json!({ "world": at }));
        let ControlAnswer::Found(found) = answer else {
            panic!("the point is found");
        };
        found.at.expect("the point shows")
    }
}

#[test]
fn supports_by_rules_and_by_hand_to_a_print_file() {
    let folder = Folder::new("supports");
    let machine = folder.file("small.json");
    let text = json!({
        "vulcan": "machine",
        "version": 1,
        "name": "Small",
        "values": {
            "size": [80, 60, 40], "pixels_x": 800, "pixels_y": 600,
            "print_name": "Small", "file_type": "pwsz", "file_ending": "pp1m",
        },
    });
    std::fs::write(&machine, text.to_string()).unwrap();
    let part = folder.file("table.stl");
    std::fs::write(&part, table_with_a_pin()).unwrap();
    let saved = folder.file("table.pp1m");

    let mut window = Window::open(&folder.file("data"));
    window.set_up_printer(&machine);
    window.picks.queue(&[&part]);
    window.click_last("Import…");
    window.press("Enter");
    window.press("Mod+2");
    window.click("Add supports");
    let held = window.held();
    let of_kind = |kind: &str| {
        held.objects
            .iter()
            .find(|object| object.1 == kind)
            .unwrap()
            .0
    };
    let (model, step) = (of_kind("scene.model"), of_kind("step.supports"));

    // Without the two rules that hold it, the tip of the pin is an island.
    window.click("Rule 1 on");
    window.click("Rule 5 on");
    let island = window.islands(model);
    assert_eq!(island.len(), 1, "{island:?}");
    let (supports, ..) = window.supports(model);

    // N goes to the island, and a click there, seen from below, adds a support.
    window.press("N");
    window.press("S");
    window.run_tool(
        "run_command",
        json!({ "command": "view.side", "params": { "side": { "choice": "bottom" } } }),
    );
    window.settle();
    let at = window.on_screen(island[0]);
    window.click_at(at, MouseButton::Primary);
    assert!(
        window.supports(model).0 == supports + 1,
        "a support is added"
    );
    assert!(window.islands(model).is_empty());

    // Drag a tip at the front edge of the table, which the view from below shows clear of
    // anything else.
    window.press("V");
    let from = window.on_screen([54.35, 10.35, 15.0]);
    let to = window.on_screen([55.35, 11.85, 15.0]);
    window.click_at(from, MouseButton::Primary);
    window.drag(vec![from, to]);
    let held_both = |window: &mut Window| {
        assert!(
            window.supports(model).2.matches("state: Held").count() == 2,
            "both hand edits are held"
        );
    };
    held_both(&mut window);

    // Tilted a little, the model keeps both hand edits.
    window.run_tool(
        "run_command",
        json!({
            "command": "object.turn",
            "params": { "objects": { "refs": [model] }, "by": { "rotation_rad": [0.02, 0.0, 0.0] } },
        }),
    );
    window.settle();
    held_both(&mut window);

    let project = folder.file("table.vulcan");
    window.picks.queue(&[&project]);
    window.press("Mod+S");
    let made_in = window.time_ms(model, step);
    window.picks.queue(&[&project]);
    window.press("Mod+O");
    // The opened project shows the run that was saved, so its supports were not made again.
    assert!(made_in.is_some());
    assert_eq!(window.time_ms(model, step), made_in);
    held_both(&mut window);
    window.press("Mod+R");
    window.picks.queue(&[&saved]);
    window.press("Mod+Shift+E");
    assert!(saved.exists());
}

impl Window {
    /// Draws frames until `done`, which a worker brings about.
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Window) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(300);
        while !done(self) {
            assert!(Instant::now() < deadline, "not so: {what}");
            std::thread::sleep(Duration::from_millis(5));
            self.settle();
        }
    }

    /// Selects the model named `model` and frames it.
    fn frame(&mut self, model: &str) {
        self.click_first(model);
        self.press("Home");
    }

    /// Clicks the middle of the 3D view, where the framed model is.
    fn click_middle(&mut self) {
        let controls = self.controls();
        let view = controls
            .iter()
            .find(|control| control.name == "3D View" && control.kind == "panel");
        let [left, top, width, height] = view.expect("the 3D view").rect;
        self.click_at(
            [left + width / 2.0, top + height / 2.0],
            MouseButton::Primary,
        );
    }

    /// Frames `model`, selects `other` and clicks `model`, which the Attach tool takes as a first
    /// click and so selects.
    fn first_click(&mut self, model: &str, other: &str) {
        self.frame(model);
        self.click_first(other);
        let other = self.selected();
        self.click_middle();
        assert!(self.selected() != other, "the click selects its model");
    }

    fn selected(&mut self) -> Vec<u64> {
        let ControlAnswer::Project(state) = self.run_tool("read_project", json!({})) else {
            panic!("the project is read");
        };
        state.selection.iter().map(|id| id.raw()).collect()
    }

    /// How many items the setting `setting` of each object of the kind `kind` holds.
    fn items(&mut self, kind: &str, setting: &str) -> Vec<usize> {
        let held = self.held();
        let of_kind = held.objects.iter().filter(|object| object.1 == kind);
        of_kind
            .map(|object| match object.2.get(setting) {
                Some(vulcan_cmd::Value::Items(items)) => items.len(),
                _ => 0,
            })
            .collect()
    }
}

#[test]
fn the_four_tools_answer_the_pointer() {
    let folder = Folder::new("tools");
    let (first, second) = (folder.file("base.stl"), folder.file("rider.stl"));
    write_box(&first, [20.0, 20.0, 20.0]);
    write_box(&second, [6.0, 6.0, 6.0]);
    let mut window = Window::open(&folder.file("data"));
    window.picks.queue(&[&first, &second]);
    window.click_last("Import…");
    window.press("Enter");

    window.click_leftmost("Drain hole");
    window.frame("base");
    window.click_middle();
    assert!(window.items("step.holes", "holes") == [1], "a hole");

    window.click_leftmost("Paint");
    window.click("Skin");
    window.click_middle();
    assert!(window.items("step.skin", "paint") == [1], "a stroke");

    // Esc forgets the first click of an attachment, so the next click is a first one again.
    window.click_leftmost("Attach");
    window.first_click("rider", "base");
    window.press("Escape");
    window.first_click("base", "rider");
    assert_eq!(window.items("scene.model", "attach"), [0, 0]);
    window.press("Escape");
    window.first_click("rider", "base");
    window.frame("base");
    window.click_middle();
    assert!(
        window.items("scene.model", "attach") == [0, 1],
        "the rider is attached"
    );

    window.click_leftmost("Cut model");
    window.click_first("base");
    window.click("Z");
    window.click("Cut now");
    assert!(window.items("step.cut", "at").len() == 1, "a cut");
}

#[test]
fn a_fin_is_drawn_and_deleted_with_the_pointer() {
    let folder = Folder::new("fin");
    let part = folder.file("table.stl");
    std::fs::write(&part, table_with_a_pin()).unwrap();
    let mut window = Window::open(&folder.file("data"));
    let params = json!({ "plate": { "ref": 2 }, "name": { "text": "Photon P1 Max" } });
    let choose = json!({ "command": "plate.set_machine", "params": params });
    window.run_tool("run_command", choose);
    window.settle();
    window.picks.queue(&[&part]);
    window.click_last("Import…");
    window.press("Enter");
    window.press("Mod+2");
    window.click("Add supports");
    let held = window.held();
    let of_kind = |kind: &str| held.objects.iter().find(|object| object.1 == kind);
    let model = of_kind("scene.model").expect("the table").0;
    // No rule makes a support of its own.
    let step = of_kind("step.supports").expect("its supports");
    let Some(vulcan_cmd::Value::Items(rules)) = step.2.get("rules") else {
        panic!("the step has rules");
    };
    for (index, rule) in rules.iter().enumerate() {
        if rule.on {
            window.click(&format!("Rule {} on", index + 1));
        }
    }

    // The table from below: its underside is at z = 10, raised by the 5 mm of the supports, and
    // the plate puts the model at (122.75, 87).
    window.press("Home");
    window.run_tool(
        "run_command",
        json!({ "command": "view.side", "params": { "side": { "choice": "bottom" } } }),
    );
    window.settle();
    window.click_leftmost("Add");
    window.click("Shape");
    window.click_last("Fin");
    let fins = |window: &mut Window| {
        let arguments = json!({ "model": model, "with_tips": true });
        let ControlAnswer::Supports(supports) = window.run_tool("read_supports", arguments) else {
            panic!("the supports are read");
        };
        supports.fin_list.expect("the fins were asked for").len()
    };

    let from = window.on_screen([126.75, 117.0, 15.0]);
    let to = window.on_screen([158.75, 117.0, 15.0]);
    window.click_at(from, MouseButton::Primary);
    assert_eq!(fins(&mut window), 0);
    window.click_at(to, MouseButton::Primary);
    assert_eq!(fins(&mut window), 1);

    // A click on the fin with the Select tool chooses it, and Delete takes it away.
    window.press("V");
    let on_it = window.on_screen([142.75, 117.0, 15.0]);
    window.click_at(on_it, MouseButton::Primary);
    window.press("Delete");
    assert_eq!(fins(&mut window), 0);
}
