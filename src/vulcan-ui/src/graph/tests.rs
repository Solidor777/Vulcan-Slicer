// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::epaint::Shape;
use egui::{Color32, Pos2, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_cmd::control::{ControlAnswer, ControlReply, ControlRequest, WaitUntil};
use vulcan_cmd::{CommandId, JobState, PanelId};
use vulcan_graph::scene::{self, PLACE, SUPPORTS, steps_of};
use vulcan_graph::{KindId, ObjectId, ParamName, ParamValues, Value};

use super::level::{Node, Shape as NodeShape, Status, step_icon};
use super::{COLOURS, GraphView, draw};
use crate::control::take_unanswered;
use crate::fixtures::{PanelBench, ScratchDir, pick_printer, scratch_dir};
use crate::icons::{ICON_FAMILY, install_fonts};
use crate::theme::{Base, Themes, apply_theme, contrast_ratio};
use crate::{AppDirs, Icon, ShellApp, ShellConfig, ThemeChoice};

/// A model's node of the colour `colour`, visible or not.
fn model(colour: &str, on: bool) -> Node {
    let id = vulcan_graph::ObjectId::from_raw(1).expect("an id");
    Node {
        id,
        shape: NodeShape::Model,
        members: vec![id],
        fold: None,
        name: "Model".to_owned(),
        facts: String::new(),
        notes: Vec::new(),
        warned: false,
        status: Status::Ready,
        on: Some(on),
        import: false,
        shown: false,
        template: false,
        icon: Icon::CUBE,
        frozen: false,
        shared: false,
        colour: colour.to_owned(),
        inputs: Vec::new(),
        output: true,
        fixed: None,
    }
}

/// The fill of the painted `node` and the colour of the icon on it.
fn painted(ctx: &egui::Context, node: &Node) -> (Color32, Color32) {
    let rect = Rect::from_min_size(Pos2::new(50.0, 50.0), draw::NODE);
    let look = draw::Look {
        zoom: 1.0,
        selected: false,
        busy: false,
        time: 0.0,
    };
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        draw::node(ui, ui.painter(), node, rect, &look);
    });
    // No renderer here takes the font textures.
    output.textures_delta.clear();
    let shapes = || output.shapes.iter().map(|clipped| &clipped.shape);
    let fill = shapes().find_map(|shape| match shape {
        Shape::Path(path) if path.closed => Some(path.fill),
        _ => None,
    });
    let ink = shapes().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == Icon::CUBE.0.to_string() => {
            Some(text.galley.job.sections[0].format.color)
        }
        _ => None,
    });
    (fill.expect("a node"), ink.expect("an icon"))
}

#[test]
fn the_icon_on_a_coloured_node_can_be_read() {
    let themes = Themes::load(&scratch_dir(), Base::Dark);
    for choice in [ThemeChoice::Dark, ThemeChoice::Light] {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        apply_theme(&ctx, &choice, &themes);
        for (_, colour) in COLOURS {
            for on in [true, false] {
                let (fill, ink) = painted(&ctx, &model(colour, on));
                let ratio = contrast_ratio(fill, ink);
                assert!(ratio >= 4.5, "{choice:?} {colour} {on}: {ratio}");
            }
        }
    }
}

/// The window over an engine of its own, in a test window.
struct Window {
    harness: Harness<'static, Option<ShellApp>>,
    folder: ScratchDir,
}

impl Window {
    fn new() -> Window {
        let folder = scratch_dir();
        pick_printer(&folder.join("data"));
        let dirs = AppDirs {
            config: folder.join("config"),
            data: folder.join("data"),
        };
        let app = ShellApp::new(ShellConfig::new(dirs)).expect("the window opens");
        let harness = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_ui_state(
                |ui, app: &mut Option<ShellApp>| {
                    let app = app.as_mut().expect("the window is open");
                    app.logic(ui.ctx());
                    app.frame(ui);
                },
                Some(app),
            );
        let mut window = Window { harness, folder };
        window.frames();
        // The lists that name the models and steps too are closed, so a name means a node.
        window.run("layout.toggle_objects", &[]);
        window.run("layout.toggle_steps", &[]);
        window
    }

    fn app(&mut self) -> &mut ShellApp {
        self.harness
            .state_mut()
            .as_mut()
            .expect("the window is open")
    }

    /// Draws a few frames, and until a worker has laid out the nodes.
    fn frames(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(300);
        let mut frames = 0;
        let mut unanswered = true;
        while frames < 6 || unanswered {
            assert!(Instant::now() < deadline, "the nodes were never laid out");
            take_unanswered(&self.harness.ctx);
            self.harness.step();
            unanswered = take_unanswered(&self.harness.ctx);
            frames += 1;
        }
    }

    /// Hides the graph panel if it shows, and shows it in front if it is hidden.
    fn toggle_graph(&mut self) {
        self.run("layout.toggle_graph", &[]);
    }

    /// Brings the graph in front of the panels it shares the bottom dock with, in a window tall
    /// enough for a chain of steps to lie in the dock.
    fn show_graph(&mut self) {
        self.harness.set_size(egui::vec2(1600.0, 2400.0));
        self.toggle_graph();
        self.toggle_graph();
    }

    /// Sends `request` as a program outside the window does and draws until it is answered.
    fn call(&mut self, request: ControlRequest) -> ControlAnswer {
        let answer: Arc<Mutex<Option<ControlReply>>> = Arc::default();
        let kept = Arc::clone(&answer);
        self.app()
            .control()
            .send(request, move |reply| *kept.lock().unwrap() = Some(reply));
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.harness.step();
            if let Some(reply) = answer.lock().unwrap().take() {
                return reply.expect("the call is not refused");
            }
            assert!(Instant::now() < deadline, "the call was not answered");
        }
    }

    fn run(&mut self, command: &str, settings: &[(&str, Value)]) {
        let params: ParamValues = settings
            .iter()
            .map(|(name, value)| (ParamName::new(name).unwrap(), value.clone()))
            .collect();
        let command = CommandId::parse(command).unwrap();
        self.call(ControlRequest::RunCommand { command, params });
        self.settle();
    }

    /// Draws until no job runs and every step is worked out.
    fn settle(&mut self) {
        self.frames();
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            let ControlAnswer::Jobs(jobs, _) = self.call(ControlRequest::ListJobs) else {
                panic!("a list of jobs");
            };
            if !jobs.iter().any(|job| job.state == JobState::Running) {
                break;
            }
            assert!(Instant::now() < deadline, "the job did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        let wait = ControlRequest::Wait {
            until: WaitUntil::StepsReady,
            limit_s: 300.0,
        };
        assert_eq!(self.call(wait), ControlAnswer::Waited { reached: true });
        self.frames();
    }

    /// Imports a box of 20 mm as the file `name` and returns its model.
    fn import(&mut self, name: &str) -> ObjectId {
        const FACES: [[usize; 4]; 6] = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let corner = |index: usize| [0, 1, 2].map(|axis| 20 * (index >> axis & 1));
        let mut text = String::from("solid b\n");
        for [a, b, c, d] in FACES {
            for triangle in [[a, b, c], [a, c, d]] {
                text.push_str("facet normal 0 0 0\nouter loop\n");
                for [x, y, z] in triangle.map(corner) {
                    text.push_str(&format!("vertex {x} {y} {z}\n"));
                }
                text.push_str("endloop\nendfacet\n");
            }
        }
        text.push_str("endsolid b\n");
        let path = self.folder.join(name);
        std::fs::write(&path, text).unwrap();
        self.run(
            "file.import",
            &[("paths", Value::List(vec![Value::Path(path)]))],
        );
        let kind = KindId::parse(scene::MODEL).unwrap();
        let document = self.app().session().editor().document();
        document
            .objects_of_kind(&kind)
            .map(vulcan_graph::Object::id)
            .last()
            .expect("a model")
    }

    fn chain(&mut self, model: ObjectId) -> Vec<ObjectId> {
        steps_of(self.app().session().editor().document(), model)
    }

    /// The kind of each step of `model`, without `step.`, and the fold it is in.
    fn kinds(&mut self, model: ObjectId) -> Vec<(String, Option<ObjectId>)> {
        let chain = self.chain(model);
        let document = self.app().session().editor().document();
        chain
            .into_iter()
            .map(|step| {
                let step = document.object(step).unwrap();
                let fold = match step.value(&ParamName::new("fold").unwrap()) {
                    Some(Value::Ref(fold)) => *fold,
                    _ => None,
                };
                (step.kind().to_string().replace("step.", ""), fold)
            })
            .collect()
    }

    /// Chooses `entry` from the menu of the node `node`.
    fn menu(&mut self, node: &str, entry: &str) {
        self.harness.get_by_label(node).click_secondary();
        self.frames();
        self.harness.get_by_label(entry).click();
        self.frames();
    }

    fn click(&mut self, label: &str) {
        self.harness.get_by_label(label).click();
        self.frames();
    }

    /// The events the toolkit gets for Ctrl+C or Ctrl+V.
    fn press(&mut self, event: egui::Event) {
        self.harness.event(event);
        self.settle();
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Some(app) = self.harness.state_mut().take() {
            app.close();
        }
    }
}

#[test]
fn a_folded_node_is_pasted_onto_another_model() {
    let mut window = Window::new();
    let a = window.import("a.stl");
    let b = window.import("b.stl");
    for kind in ["step.hollow", "step.repair", "step.skin"] {
        let kind = Value::Text(kind.to_owned());
        window.run(
            "step.add",
            &[("model", Value::Ref(Some(a))), ("kind", kind)],
        );
    }
    // The added steps follow the Place of the import.
    let steps: Vec<ObjectId> = window.chain(a)[2..5].to_vec();
    window.run(
        "graph.fold",
        &[
            ("steps", Value::RefList(steps)),
            ("name", Value::Text("Shell".to_owned())),
        ],
    );
    window.show_graph();

    window.menu("a", "Open");
    window.click("Shell");
    window.press(egui::Event::Copy);
    window.click("Scene");
    window.menu("b", "Open");
    let before = window.kinds(b);
    window.press(egui::Event::Paste("Shell".to_owned()));

    let after = window.kinds(b);
    println!("B before {before:?}\nB after {after:?}");
    let kinds: Vec<&str> = after.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["import", "place", "hollow", "repair", "skin"]);
    let fold = after[2].1.expect("a fold");
    assert!(after[2..].iter().all(|step| step.1 == Some(fold)));
    // The call is refused without a result.
    let result = window.call(ControlRequest::ReadResult {
        model: b,
        step: None,
    });
    let ControlAnswer::Result(result) = result else {
        panic!("a result");
    };
    assert!(result.triangles > 12, "{result:?}");

    // The new node is marked and lies below the step it follows.
    let node = window.harness.get_by_label("Shell");
    assert_eq!(
        node.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    let node = node.rect();
    let above = window.harness.get_by_label("Place").rect();
    assert!(node.top() > above.top(), "{node:?} {above:?}");
}

#[test]
fn the_middle_of_the_graph_stays_in_the_middle_of_its_panel() {
    let mut window = Window::new();
    window.import("box.stl");
    window.show_graph();
    window.settle();
    let graph = PanelId::parse("graph.view").unwrap();
    let from_middle = |window: &mut Window| {
        let node = window.harness.get_by_label("box").rect().center();
        node - window.app().dock().panel_rect(&graph).unwrap().center()
    };
    let before = from_middle(&mut window);

    let size = window.harness.ctx.content_rect().size();
    window.harness.set_size(size + egui::vec2(400.0, 300.0));
    window.frames();

    let after = from_middle(&mut window);
    assert!(
        (after - before).length() < 2.0,
        "{before:?} became {after:?}"
    );
}

#[test]
fn a_cut_takes_no_step_that_was_only_added_while_the_graph_was_away() {
    let mut window = Window::new();
    let a = window.import("a.stl");
    window.show_graph();
    window.menu("a", "Open");
    window.toggle_graph();
    for kind in ["step.hollow", "step.repair", "step.skin"] {
        let kind = Value::Text(kind.to_owned());
        window.run(
            "step.add",
            &[("model", Value::Ref(Some(a))), ("kind", kind)],
        );
    }
    window.toggle_graph();

    window.press(egui::Event::Cut);

    let after = window.kinds(a);
    let kinds: Vec<&str> = after.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["import", "place", "hollow", "repair"]);
}

#[test]
fn each_kind_of_step_has_its_own_icon() {
    let mut bench = PanelBench::new(Box::new(GraphView::default()));
    let model = bench.import_boxes(&[[[0.0; 3], [20.0; 3]]]);
    let kind = Value::Text(SUPPORTS.to_owned());
    bench.run(
        "step.add",
        &[("model", Value::Ref(Some(model))), ("kind", kind)],
    );
    let supports = bench.first_of(SUPPORTS);
    let settings = [
        ("model", Value::Ref(Some(model))),
        ("kind", Value::Text(PLACE.to_owned())),
        ("after", Value::Ref(Some(supports))),
    ];
    bench.run("step.add", &settings);
    let document = bench.engine().session().editor().document();
    let chain = steps_of(document, model);
    let icons: Vec<(String, Icon)> = chain
        .iter()
        .map(|&step| {
            let kind = document.object(step).unwrap().kind().to_string();
            (kind, step_icon(document, &chain, step))
        })
        .collect();
    println!("{icons:?}");
    let kinds: Vec<&str> = icons.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(
        kinds,
        ["step.import", "step.place", "step.supports", "step.place"]
    );
    let different: BTreeSet<char> = icons.iter().map(|(_, icon)| icon.0).collect();
    assert_eq!(different.len(), 4, "{icons:?}");
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let font = egui::FontId::new(13.0, egui::FontFamily::Name(ICON_FAMILY.into()));
        for (_, icon) in &icons {
            assert!(ui.fonts_mut(|fonts| fonts.has_glyph(&font, icon.0)));
        }
    });
    output.textures_delta.clear();
}
