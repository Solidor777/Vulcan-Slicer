// SPDX-License-Identifier: AGPL-3.0-only

use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_graph::Value;
use vulcan_profile::Kind;

use super::{OpenProfiles, ProfilesWindow};
use crate::fixtures::PanelBench;
use crate::{PanelContext, PanelView};

impl PanelView for ProfilesWindow {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        self.show(ui.ctx(), cx, true);
    }
}

/// A bench with the saved resin "Grey", exposure 2.4 s, shown in the Profiles window.
fn bench() -> PanelBench {
    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    let mut bench = PanelBench::new(Box::new(window));
    let resin = || Value::Choice("resin".to_owned());
    let name = || Value::Text("Grey".to_owned());
    bench.run("profile.new", &[("kind", resin()), ("name", name())]);
    let values = Value::Text(r#"{"exposure": 2.4}"#.to_owned());
    bench.run(
        "profile.set",
        &[("kind", resin()), ("name", name()), ("values", values)],
    );
    // The window was drawn before the resin was there.
    let window = bench.harness.get_by_label("Grey");
    window.click();
    bench.harness.run();
    bench
}

fn exposure_field(bench: &PanelBench) -> egui_kittest::Node<'_> {
    let harness = &bench.harness;
    harness.get_by_role_and_label(Role::SpinButton, "Exposure")
}

fn exposure(bench: &PanelBench) -> f64 {
    let node = exposure_field(bench);
    node.accesskit_node()
        .numeric_value()
        .expect("a number field")
}

fn type_exposure(bench: &mut PanelBench, text: &str) {
    exposure_field(bench).click();
    bench.harness.run();
    bench
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    bench.harness.event(egui::Event::Text(text.to_owned()));
    bench.harness.key_press(egui::Key::Enter);
    bench.harness.run();
}

#[test]
fn a_changed_value_shows_its_old_one_and_the_arrow_brings_it_back() {
    let mut bench = bench();
    assert!(bench.harness.query_by_label("was 2.40 s").is_none());

    type_exposure(&mut bench, "2.6");
    assert!(bench.harness.query_by_label("was 2.40 s").is_some());
    assert!((exposure(&bench) - 2.6).abs() < 1e-9);

    let reset = "Reset Exposure to the saved value";
    bench.harness.get_by_label(reset).click();
    bench.harness.run();
    assert!((exposure(&bench) - 2.4).abs() < 1e-9);
    assert!(bench.harness.query_by_label("was 2.40 s").is_none());
}

#[test]
fn closing_with_changes_offers_three_named_ways() {
    let mut bench = bench();
    type_exposure(&mut bench, "2.6");

    bench.harness.get_by_label("Close window").click();
    bench.harness.run();

    for button in ["Save to Grey", "Throw changes away", "Keep editing"] {
        assert!(bench.harness.query_by_label(button).is_some(), "{button}");
    }
}
