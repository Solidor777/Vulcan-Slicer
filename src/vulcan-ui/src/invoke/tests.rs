// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the file picks and the parameter prompt.

use std::sync::Arc;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::Registry;
use vulcan_graph::Editor;
use vulcan_graph::project::ViewState;

use super::*;
use crate::asks::{Asked, ask};
use crate::fixtures::PanelBench;
use crate::fixtures::say_registry;
use crate::profiles::{OpenProfiles, ProfilesWindow};
use crate::properties::PropertiesView;
use crate::{GraphUiMod, View3dUiMod};
use vulcan_graph::scene::steps_of;
use vulcan_profile::Kind;

fn name(text: &str) -> ParamName {
    ParamName::new(text).unwrap()
}

fn rename() -> CommandDef {
    let params = ParamSchema::new(vec![ParamDef {
        name: name("name"),
        label: "Name".to_owned(),
        ty: ParamType::Text {
            multiline: false,
            max_chars: 80,
        },
        default: None,
        help: "The new name.".to_owned(),
    }])
    .unwrap();
    let id = CommandId::parse("t.rename").unwrap();
    CommandDef::new(id, "Rename", |_, _| Ok(())).with_params(params)
}

#[test]
fn a_pick_gives_its_answer_and_a_dropped_one_is_cancelled() {
    let chosen = PathBuf::from("a.stl");
    let pick = PendingPick::answered(Some(chosen.clone()));
    assert_eq!(pick.poll(), Poll::Ready(Some(chosen)));
    let (reply, pick) = PendingPick::<PathBuf>::channel();
    assert_eq!(pick.poll(), Poll::Pending);
    drop(reply);
    assert_eq!(pick.poll(), Poll::Ready(None));
}

#[test]
fn the_picker_names_kinds_in_words() {
    let strings = Strings::new(say_registry());
    let endings = |endings: &[&str]| -> Vec<String> {
        endings.iter().map(|&ending| ending.to_owned()).collect()
    };
    let models: Vec<&str> = Format::ALL
        .iter()
        .flat_map(|format| format.extensions())
        .copied()
        .collect();

    let kinds = file_kinds(&strings, &endings(&models));
    assert_eq!(kinds[0].name, "3D models");
    assert_eq!(kinds[0].extensions, models);
    let alone: Vec<&str> = kinds[1..].iter().map(|kind| kind.name.as_str()).collect();
    assert_eq!(alone, ["STL", "OBJ", "PLY", "3MF", "AMF", "FBX"]);
    for (offered, name) in [
        (vec!["vulcan"], "Vulcan project"),
        (vec!["pwsz"], "Print file"),
        (vec!["png"], "PNG picture"),
    ] {
        assert_eq!(file_kinds(&strings, &endings(&offered))[0].name, name);
    }
    assert!(kinds.iter().all(|kind| !kind.name.contains('.')));
}

#[test]
fn a_path_to_write_gets_the_first_extension() {
    let schema = ParamSchema::new(vec![ParamDef {
        name: name("path"),
        label: "File".to_owned(),
        ty: ParamType::FilePath {
            save: true,
            extensions: vec!["stl".to_owned()],
        },
        default: None,
        help: "The file.".to_owned(),
    }])
    .unwrap();
    let mut params = ParamValues::from([(name("path"), Value::Path("part".into()))]);
    add_save_extensions(&schema, &mut params);
    assert_eq!(params[&name("path")], Value::Path("part.stl".into()));
}

#[test]
fn a_prompt_names_a_missing_value_and_runs_with_the_typed_one() {
    let registry: Arc<Registry> = say_registry();
    let session = Session::new(Arc::clone(&registry));
    let strings = Strings::new(registry);
    let state = (
        ParamPrompt::new(&rename(), "Rename".to_owned()),
        PromptAnswer::Open,
    );
    let mut harness = Harness::new_ui_state(
        move |ui, (prompt, answer): &mut (ParamPrompt, PromptAnswer)| {
            let env = PromptEnv {
                strings: &strings,
                dialogs: None,
                session: &session,
            };
            if *answer == PromptAnswer::Open {
                *answer = prompt.show(ui.ctx(), &env);
            }
        },
        state,
    );
    harness.run();
    harness.get_by_label("OK").click();
    harness.run();
    harness.get_by_label("Name is needed.");
    harness.get_by_label("Name").focus();
    harness.run();
    harness.get_by_label("Name").type_text("lid");
    harness.run();
    harness.get_by_label("OK").click();
    harness.run();
    let params = ParamValues::from([(name("name"), Value::Text("lid".to_owned()))]);
    assert_eq!(harness.state().1, PromptAnswer::Run(params));
}

#[test]
fn a_saved_project_suggests_its_name_with_an_offered_ending() {
    let registry = say_registry();
    let mut session = Session::new(Arc::clone(&registry));
    let editor = Editor::new(Arc::clone(registry.catalog()));
    let path = Some(PathBuf::from("part.vulcan"));
    session.set_project(editor, path, ViewState::default(), Vec::new());
    let strings = Strings::new(registry);
    let suggested = |ending: &str| suggested_name(&strings, &session, &[ending.to_owned()]);
    assert_eq!(suggested("stl"), "part.stl");
    assert_eq!(suggested("vulcan"), "part.vulcan");
}

/// Points at the name of a setting and then at its field, both called `name`, and finds `help`
/// shown for each.
fn hovers<State>(harness: &mut Harness<'_, State>, name: &str, help: &str) {
    for part in ["name", "field"] {
        harness.remove_cursor();
        harness.run_ok();
        assert!(
            harness.query_by_label(help).is_none(),
            "{help}: shown unasked"
        );
        // The name is a label, whose text is its value; the field is known by that name.
        match part {
            "name" => {
                let label = harness.get_all_by_value(name).next();
                label.expect("the setting has a name").hover();
            }
            _ => harness.get_by_label(name).hover(),
        }
        harness.run_ok();
        assert!(
            harness.query_by_label(help).is_some(),
            "{name} {part}: {help}"
        );
        println!("{name}, {part}: {help}");
    }
}

#[test]
fn a_settings_help_shows_on_hover_in_the_panel_the_profiles_window_and_a_dialog() {
    let mut panel = PanelBench::new(Box::new(PropertiesView));
    let model = panel.import();
    let step = steps_of(panel.engine().session().editor().document(), model)[1];
    let selected = [
        ("objects", Value::RefList(vec![model])),
        ("step", Value::Ref(Some(step))),
    ];
    panel.run("select.set", &selected);
    hovers(
        &mut panel.harness,
        "Scale X",
        "Factor along the model's own X.",
    );

    let mut window = ProfilesWindow::default();
    window.open(OpenProfiles::Show(Kind::Resin, "Grey".to_owned()));
    let mut profiles = PanelBench::new(Box::new(window));
    let kind = ("kind", Value::Choice("resin".to_owned()));
    let grey = ("name", Value::Text("Grey".to_owned()));
    profiles.run("profile.new", &[kind, grey]);
    // The window was drawn before the resin was there.
    profiles.harness.get_by_label("Grey").click();
    profiles.harness.run();
    let help = "How thick each layer is. Thinner looks smoother and prints slower.";
    hovers(&mut profiles.harness, "Layer height", help);

    let registry: Arc<Registry> = say_registry();
    let session = Session::new(Arc::clone(&registry));
    let strings = Strings::new(registry);
    let prompt = ParamPrompt::new(&rename(), "Rename".to_owned());
    let mut dialog = Harness::new_ui_state(
        move |ui, prompt: &mut ParamPrompt| {
            let env = PromptEnv {
                strings: &strings,
                dialogs: None,
                session: &session,
            };
            prompt.show(ui.ctx(), &env);
        },
        prompt,
    );
    dialog.run();
    hovers(&mut dialog, "Name", "The new name.");
}

#[test]
fn the_exposure_test_asks_from_the_resin_and_says_what_the_printer_can_do() {
    let mut bench = PanelBench::new(Box::new(PropertiesView));
    bench.import();
    bench.pick_resin();
    let plate = Value::Ref(Some(bench.first_of(vulcan_graph::scene::SLICE)));
    let exposure = [
        ("step", plate),
        ("name", Value::Text("exposure".to_owned())),
        (
            "value",
            Value::Number {
                value: 2.5,
                unit: vulcan_graph::Unit::Second,
            },
        ),
    ];
    bench.run("step.set", &exposure);
    let session = bench.engine().session();
    let id = CommandId::parse("plate.exposure_test").unwrap();
    let def = session.registry().command(&id).unwrap();
    let strings = Strings::new(Arc::clone(session.registry()));
    let (graph, view) = (GraphUiMod::default(), View3dUiMod::default());
    let asked = ask(def, session, &strings, &graph, &view, None);
    let Some(Asked::Prompt(mut prompt)) = asked else {
        panic!("the command asks for its times");
    };
    let mut harness = Harness::new_ui(|ui| {
        let env = PromptEnv {
            strings: &strings,
            dialogs: None,
            session,
        };
        prompt.show(ui.ctx(), &env);
    });
    harness.run();
    harness.get_by_label("This printer can test two times at once.");
    for (name, shown) in [
        ("Shortest time", "2.5"),
        ("Time step", "0.5"),
        ("Copies", "2"),
    ] {
        let field = harness.get_by_label(name);
        let value = field.value().unwrap_or_default();
        println!("{name}: {value}");
        assert!(value.starts_with(shown), "{name}: {value}");
    }
}
