// SPDX-License-Identifier: AGPL-3.0-only

use egui_kittest::kittest::{NodeT, Queryable};
use vulcan_graph::scene::{SUPPORTS, steps_of};
use vulcan_graph::{Item, ObjectId, Value, built_in_name};
use vulcan_support::RuleResult;

use super::cards::made_line;
use super::rules::RulesView;
use crate::Strings;
use crate::fixtures::PanelBench;
use crate::lists::is_kind;

/// The Rules panel over an imported model that was given supports with its button.
fn supported() -> (PanelBench, ObjectId) {
    let mut bench = PanelBench::new(Box::new(RulesView));
    // Tall enough for five cards with one of them open.
    bench.harness.set_size(egui::vec2(400.0, 900.0));
    let model = bench.import();
    bench.harness.get_by_label("Add supports").click();
    bench.draw();
    bench.wait_for_steps();
    let document = bench.engine().session().editor().document();
    let step = steps_of(document, model)
        .into_iter()
        .find(|&step| is_kind(document, step, SUPPORTS))
        .unwrap();
    (bench, step)
}

fn rules(bench: &PanelBench, step: ObjectId) -> Vec<Item> {
    let document = bench.engine().session().editor().document();
    let held = document
        .object(step)
        .unwrap()
        .value(&built_in_name("rules"));
    let Some(Value::Items(rules)) = held else {
        panic!("a Supports step has rules");
    };
    rules.clone()
}

fn entries(bench: &PanelBench) -> usize {
    bench
        .engine()
        .session()
        .editor()
        .history()
        .entries()
        .count()
}

#[test]
fn add_supports_fills_the_panel() {
    let (bench, _) = supported();
    for number in 1..=5 {
        let grip = format!("Drag rule {number}");
        assert!(bench.harness.query_by_label(&grip).is_some(), "{grip}");
    }
    assert!(bench.harness.query_by_label("Drag rule 6").is_none());
}

#[test]
fn the_fields_of_a_card_stay_inside_a_narrow_panel() {
    const WIDTH: f32 = 200.0;
    let (mut bench, _) = supported();
    bench.harness.set_size(egui::vec2(WIDTH, 900.0));
    bench.draw();
    let third = "Rule 3: Medium tree on overhangs from 45°";
    bench.harness.get_by_label(third).click();
    bench.draw();
    bench.harness.get_by_label("Edit type").click();
    bench.draw();
    bench.draw();

    let roles = [
        egui::accesskit::Role::SpinButton,
        egui::accesskit::Role::ComboBox,
    ];
    let outside: Vec<(String, f32)> = roles
        .into_iter()
        .flat_map(|role| bench.harness.query_all_by_role(role))
        .filter(|node| node.rect().right() > WIDTH)
        .map(|node| {
            let name = node.accesskit_node().label().unwrap_or_default();
            (name, node.rect().right())
        })
        .collect();
    assert_eq!(outside, []);
}

#[test]
fn the_rules_fit_a_narrow_panel() {
    let (mut bench, _) = supported();
    for width in [140.0, 170.0] {
        bench.harness.set_size(egui::vec2(width, 1600.0));
        bench.draw();
        bench.draw();
        for name in ["Lift", "Raft thickness", "Braces from", "Layer read"] {
            let label = bench
                .harness
                .get_by_role_and_label(egui::accesskit::Role::Label, name)
                .rect();
            let field = bench
                .harness
                .get_by_role_and_label(egui::accesskit::Role::SpinButton, name)
                .rect();
            assert!(label.right() <= width, "{name} at {width}: {label:?}");
            assert!(field.right() <= width, "{name} at {width}: {field:?}");
            assert!(field.top() >= label.bottom(), "{name} at {width}");
        }
    }
}

#[test]
fn a_card_changes_its_rule() {
    let (mut bench, step) = supported();
    let third = "Rule 3: Medium tree on overhangs from 45°";
    bench.harness.get_by_label(third).click();
    bench.draw();
    let count = entries(&bench);
    let spacing = |bench: &PanelBench| {
        let node = bench
            .harness
            .get_by_role_and_label(egui::accesskit::Role::SpinButton, "Spacing");
        node.click();
    };
    spacing(&bench);
    bench.draw();
    bench
        .harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    bench.harness.event(egui::Event::Text("3".to_owned()));
    bench.harness.key_press(egui::Key::Enter);
    bench.draw();
    bench.wait_for_steps();
    let rule = &rules(&bench, step)[2];
    assert_eq!(rule.values[&built_in_name("spacing")], Value::mm(3.0));
    assert_eq!(entries(&bench), count + 1);
}

#[test]
fn a_dragged_card_changes_the_order() {
    let (mut bench, step) = supported();
    let numbers = |bench: &PanelBench| -> Vec<u32> {
        rules(bench, step).iter().map(|rule| rule.number).collect()
    };
    assert_eq!(numbers(&bench), [1, 2, 3, 4, 5]);
    let from = bench.harness.get_by_label("Drag rule 3").rect().center();
    let top = bench.harness.get_by_label("Drag rule 1").rect().center();
    let to = top - egui::vec2(0.0, 10.0);
    bench.harness.drag_at(from);
    bench.draw();
    bench.harness.hover_at(to);
    bench.draw();
    bench.harness.drop_at(to);
    bench.draw();
    bench.wait_for_steps();
    assert_eq!(numbers(&bench), [3, 1, 2, 4, 5]);
}

#[test]
fn fin_is_offered_only_for_areas() {
    let (mut bench, _) = supported();
    let greyed = [
        (
            "Rule 2: ",
            "Rule 2: Medium tree on islands over 1 mm²",
            false,
        ),
        ("Rule 1: ", "Rule 1: Heavy vertical on lowest points", true),
    ];
    for (number, name, grey) in greyed {
        bench.harness.get_by_label(name).click();
        bench.draw();
        bench
            .harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Shape")
            .click();
        bench.draw();
        let fin = bench
            .harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "Fin");
        assert_eq!(fin.accesskit_node().is_disabled(), grey);
        bench.harness.key_press(egui::Key::Escape);
        bench.draw();
        // The open card closes, so that the next one has the only drop-down of shapes.
        bench.harness.get_by_label_contains(number).click();
        bench.draw();
    }
}

#[test]
fn the_card_counts_fins_and_supports() {
    let bench = PanelBench::new(Box::new(RulesView));
    let registry = bench.engine().session().registry();
    let strings = Strings::new(std::sync::Arc::clone(registry));
    let made = RuleResult {
        rule: 1,
        tips: 1,
        unreached: Vec::new(),
        fins: 9,
        fin_layer_mm2: 40.6,
    };
    assert_eq!(
        made_line(&strings, &made),
        "9 fins, 1 support. Fins add up to 41 mm² to a layer."
    );
}
