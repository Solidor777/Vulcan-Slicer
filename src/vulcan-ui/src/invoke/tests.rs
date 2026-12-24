// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the file picks and the parameter prompt.

use std::sync::Arc;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::Registry;
use vulcan_graph::Editor;
use vulcan_graph::project::ViewState;

use super::*;
use crate::fixtures::say_registry;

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
