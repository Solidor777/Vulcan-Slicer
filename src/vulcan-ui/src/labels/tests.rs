// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the command labels.

use std::collections::BTreeMap;

use vulcan_cmd::{Action, CommandId};

use super::*;
use crate::Strings;
use crate::fixtures::say_registry;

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
