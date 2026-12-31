// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the command labels.

use std::collections::BTreeMap;

use vulcan_cmd::{Action, CommandId};

use super::*;
use crate::Strings;
use crate::fixtures::{PanelBench, say_registry};
use crate::{PanelContext, PanelView};

/// An action reads as its command's label, or as the label of the option it chooses.
#[test]
fn an_action_is_named_after_its_command_or_option() {
    let registry = say_registry();
    let strings = Strings::new(registry.clone());
    let command = CommandId::parse("say.word").unwrap();
    let toggles = BTreeMap::new();
    let text = |action| action_text(&strings, &registry, &toggles, &action);
    assert_eq!(text(Action::Command(command.clone())), "Say");
    let choice = Action::Choice {
        command,
        option: "soft".to_owned(),
    };
    assert_eq!(text(choice), "Softly");
}

/// A panel that draws nothing, for a test that only reads the project.
struct Blank;

impl PanelView for Blank {
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PanelContext<'_>) {}
}

/// The Place step before the supports and the one after them are told apart, and a name a person
/// gave wins over both.
#[test]
fn the_two_places_have_two_names() {
    let mut bench = PanelBench::new(Box::new(Blank));
    let model = bench.import();
    let names = |bench: &PanelBench| -> Vec<String> {
        let session = bench.engine().session();
        let document = session.editor().document();
        let strings = Strings::new(session.registry().clone());
        scene::steps_of(document, model)
            .into_iter()
            .map(|step| step_name(document, session.editor().catalog(), &strings, step))
            .collect()
    };
    assert_eq!(names(&bench), ["Import", "Place"]);
    bench.run("support.add", &[("models", Value::RefList(vec![model]))]);
    assert_eq!(
        names(&bench),
        ["Import", "Tilt and size", "Supports", "Position"]
    );
    let first = scene::steps_of(bench.engine().session().editor().document(), model)[1];
    bench.run(
        "step.rename",
        &[
            ("step", Value::Ref(Some(first))),
            ("name", Value::Text("Lean".to_owned())),
        ],
    );
    assert_eq!(names(&bench)[1], "Lean");
}
