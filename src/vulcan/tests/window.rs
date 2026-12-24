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
use vulcan_cmd::{JobState, Key, KeyChord, Modifiers};
use vulcan_ui::{AppDirs, FileDialogs, PendingPick, ShellApp, ShellConfig};

use crate::common::{Folder, assert_corners, write_stl};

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
    fn pick_open(&self, _title: &str, _extensions: &[String]) -> PendingPick {
        self.one()
    }

    fn pick_open_many(&self, _title: &str, _extensions: &[String]) -> PendingPick<Vec<PathBuf>> {
        PendingPick::answered(Some(self.next()))
    }

    fn pick_save(&self, _title: &str, _extensions: &[String], _name: &str) -> PendingPick {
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
                    app.keep_control_awake(ui.ctx());
                    app.frame(ui);
                },
                app,
            );
        frames(&mut harness);
        harness.get_by_label("Edit").click();
        frames(&mut harness);
        // The menu entry comes before the panel tab of the same name.
        let entry = harness.get_all_by_label("Settings").next();
        entry.expect("the Edit menu has Settings").click();
        frames(&mut harness);
        harness.get_by_label("Outside control").click();
        frames(&mut harness);
        harness
            .get_by_label("Let programs on this computer control Vulcan")
            .click();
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
        let deadline = Instant::now() + Duration::from_secs(30);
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
        let deadline = Instant::now() + Duration::from_secs(30);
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
        self.run_tool("wait", json!({ "until": "steps_ready" }));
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
        "values": { "size": [60, 40, 20], "pixels_x": 600, "pixels_y": 400 },
    });
    std::fs::write(&machine, text.to_string()).unwrap();
    let part = folder.file("box.stl");
    std::fs::write(&part, open_box()).unwrap();
    let saved = folder.file("box.pp1m");

    let mut window = Window::open(&folder.file("data"));
    window.click("Edit");
    window.click("Profiles...");
    window.picks.queue(&[&machine]);
    window.click_leftmost("Import");
    window.press("Escape");
    window.click("Machine");
    window.click_last("Small");

    // A new resin with every value a print needs.
    window.click("Resin");
    window.click("New resin");
    window.enter("Name", "Grey");
    window.click("Create");
    window.enter("Layer height", "0.05");
    window.enter("Exposure", "2.5");
    window.enter("Bottom exposure", "30");
    window.enter("Find a setting", "lift");
    for name in ["Bottom lift", "Lift"] {
        window.enter(name, "6");
        window.enter(&format!("{name} speed"), "1");
    }
    window.enter("Find a setting", "return speed");
    window.enter("Bottom return speed", "1");
    window.enter("Return speed", "1");
    window.click_last("Save");
    window.press("Escape");
    window.click("Resin");
    window.click_last("Grey");

    window.picks.queue(&[&part]);
    window.click_last("Import");

    // Slicing the open box closes gaps, and their fix leads to the layer.
    window.press("Mod+R");
    window.click("Problems");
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

    let ControlAnswer::Slice(slice, _) = window.run_tool("read_slice", json!({})) else {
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
    window.click("Profiles...");
    window.picks.queue(&[&saved]);
    window.click_leftmost("Import");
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
    let [x, y] = window.places("Open project")[0];
    window.click_at([x, y + 80.0], MouseButton::Secondary);
    // The menu's entry comes after the empty view's button of the same name.
    let entry = *window.places("Import").last().unwrap();
    window.click_at(entry, MouseButton::Primary);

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
    for (row, field) in [(0, "Turn X"), (1, "Turn Z")] {
        let at = window.places("Place")[row];
        window.click_at(at, MouseButton::Primary);
        window.click(field);
        window.type_text("90");
        window.press("Enter");
    }

    // The graph, and into the first model's steps with a double click on its node.
    window.click("View");
    window.click("Workspace");
    window.click("Graph");
    window.press("Escape");
    let model = Place::Control("first".to_owned());
    let double = MouseAction::DoubleClick(model, MouseButton::Primary);
    window.mouse(double, Modifiers::default());

    // Dropping the step added last on the wire behind the import moves it there.
    let added = window.places("Place")[1];
    let below_import = window.places("Output of Import")[0][1] + 14.0;
    window.drag(vec![added, [added[0], below_import]]);
    window.click("Tidy");
    let moved = window.places("Place")[0];
    window.click_at(moved, MouseButton::Secondary);
    window.click("Show this step");

    // Two marked nodes move together.
    let import = window.places("Import")[0];
    for at in [import, window.places("Place")[1]] {
        let click = MouseAction::Click(Place::At(at), MouseButton::Primary);
        window.mouse(click, command);
    }
    window.drag(vec![import, [import[0] - 90.0, import[1]]]);
    for (step, x, y) in [(3, -90.0, 0.0), (4, -90.0, 116.0)] {
        let at = [x, y].map(vulcan_cmd::Value::number);
        assert_eq!(window.node(step), vulcan_cmd::Value::List(at.to_vec()));
    }

    // Back to preparing: rename, step back in the history, rename the other.
    window.click("View");
    window.click("Workspace");
    window.click("Prepare");
    window.press("Escape");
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
