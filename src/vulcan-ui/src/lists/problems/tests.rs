// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the buttons of the problems, driven over a real engine.

use std::time::{Duration, Instant};

use egui_kittest::kittest::Queryable;
use vulcan_cmd::JobState;
use vulcan_cmd::engine::Ran;
use vulcan_graph::Value;

use super::super::steps::StepsPanel;
use crate::fixtures::{PanelBench, scratch_dir};
use crate::lists::issues::IssuesPanel;
use crate::{PanelContext, PanelView};

/// The Issues panel above the Steps panel.
#[derive(Default)]
struct Both {
    issues: IssuesPanel,
    steps: StepsPanel,
}

impl PanelView for Both {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let half = egui::vec2(ui.available_width(), ui.available_height() / 2.0);
        let down = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(half, down, |ui| {
            ui.push_id("issues", |ui| self.issues.ui(ui, cx));
        });
        ui.allocate_ui_with_layout(half, down, |ui| {
            ui.push_id("steps", |ui| self.steps.ui(ui, cx));
        });
    }
}

/// Draws frames until `done`, which `what` names.
fn wait(bench: &mut PanelBench, what: &str, done: impl Fn(&PanelBench) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !done(bench) {
        assert!(Instant::now() < deadline, "waited too long until {what}");
        std::thread::sleep(Duration::from_millis(5));
        bench.harness.step();
    }
    bench.draw();
}

#[test]
fn the_repair_button_adds_a_step_and_its_row_says_what_it_did() {
    let folder = scratch_dir();
    let path = folder.join("open.stl");
    // A tetrahedron that lacks one face.
    let corners = [[0, 0, 0], [10, 0, 0], [0, 10, 0], [0, 0, 10]];
    let mut text = String::from("solid t\n");
    for triangle in [[0, 2, 1], [0, 1, 3], [0, 3, 2]] {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for [x, y, z] in triangle.map(|corner: usize| corners[corner]) {
            text.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        text.push_str("endloop\nendfacet\n");
    }
    text.push_str("endsolid t\n");
    std::fs::write(&path, text).unwrap();

    let mut bench = PanelBench::new(Box::new(Both::default()));
    let paths = Value::List(vec![Value::Path(path)]);
    let Ran::Job(id) = bench.run("file.import", &[("paths", paths)]) else {
        panic!("an import is a job");
    };
    wait(&mut bench, "the import ends", |bench| {
        let jobs = bench.engine().jobs();
        !jobs
            .iter()
            .any(|job| job.id == id && job.state == JobState::Running)
    });
    wait(&mut bench, "the open edges are counted", |bench| {
        bench.harness.query_by_label("Repair").is_some()
    });

    bench.harness.get_by_label("Repair").click();
    bench.draw();
    bench.wait_for_steps();

    assert!(
        bench
            .harness
            .query_by_label_contains("1 hole filled")
            .is_some()
    );
}
