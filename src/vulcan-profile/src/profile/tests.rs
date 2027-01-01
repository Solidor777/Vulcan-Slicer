// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of one profile.

use std::path::Path;

use vulcan_graph::{ParamName, Value};

use crate::support::STARTING_RULES;
use crate::{Kind, Library, MachineValues, Profile, ProfileError};

fn name(text: &str) -> ParamName {
    ParamName::new(text).expect("a setting name")
}

fn seconds(value: f64) -> Value {
    Value::Number {
        value,
        unit: vulcan_graph::Unit::Second,
    }
}

#[test]
fn a_copy_for_another_machine_marks_what_depends_on_it() {
    let mut resin = Profile::new(Kind::Resin, "Grey");
    resin.set(&name("exposure"), seconds(2.4)).unwrap();
    resin
        .set(
            &name("density"),
            Value::Number {
                value: 1.1,
                unit: vulcan_graph::Unit::GramPerMillilitre,
            },
        )
        .unwrap();

    let machine = Profile::new(Kind::Machine, "Other");
    let mut copy = resin.for_machine(&machine, "Grey on Other");

    assert!(copy.to_check.contains(&name("exposure")));
    assert!(!copy.to_check.contains(&name("density")));
    copy.set(&name("exposure"), seconds(2.4)).unwrap();
    assert!(!copy.to_check.contains(&name("exposure")));
}

#[test]
fn a_value_outside_its_limits_names_the_field() {
    let text = r#"{"vulcan": "resin", "version": 1, "name": "Grey", "values": {"exposure": 601}}"#;

    let error = Profile::from_text(text).unwrap_err();

    assert!(matches!(error, ProfileError::Field { .. }));
    assert!(error.to_string().contains("Exposure"), "{error}");
}

#[test]
fn a_second_lift_needs_a_speed_for_the_way_down() {
    let mut resin = Profile::new(Kind::Resin, "Grey");
    let number = |value, unit| Value::Number { value, unit };
    resin
        .set(
            &name("normal_lift_2"),
            number(2.0, vulcan_graph::Unit::Millimetre),
        )
        .unwrap();
    resin
        .set(
            &name("normal_lift_2_speed"),
            number(1.0, vulcan_graph::Unit::MillimetrePerSecond),
        )
        .unwrap();

    let missing: Vec<&str> = resin
        .missing()
        .iter()
        .map(|field| field.def.name.as_str())
        .collect();

    assert!(missing.contains(&"normal_return_2_speed"), "{missing:?}");
}

#[test]
fn a_rule_list_keeps_its_rules_and_types_in_its_file() {
    // Opening reads the folder only, so a folder that does not exist holds the built-in ones.
    let library = Library::open(Path::new("no-such-folder"));
    let mut list = library
        .get(Kind::SupportRules, STARTING_RULES)
        .expect("the built-in rule list")
        .clone();
    let Some(Value::Items(rules)) = list.values.get_mut(&name("rules")) else {
        panic!("a rule list holds rules");
    };
    rules[2].on = false;
    rules[2].values.insert(name("spacing"), Value::mm(2.5));

    assert_eq!(Profile::from_text(&list.to_text()), Ok(list));
}

#[test]
fn a_profile_without_the_new_settings_starts_automatic() {
    let text = |kind: &str| {
        format!(r#"{{"vulcan": "{kind}", "version": 1, "name": "Old", "values": {{}}}}"#)
    };
    let machine = Profile::from_text(&text("machine")).unwrap();
    assert_eq!(MachineValues::of(&machine).times_in_layer, "automatic");
    let resin = Profile::from_text(&text("resin")).unwrap();
    assert_eq!(
        resin.values.get(&name("support_exposure")),
        Some(&seconds(0.0))
    );
    assert!(!resin.to_text().contains("support_exposure"));
}

#[test]
fn a_resin_without_a_light_power_starts_at_full() {
    let text = r#"{"vulcan": "resin", "version": 1, "name": "Old", "values": {}}"#;

    let resin = Profile::from_text(text).unwrap();

    let full = Value::Number {
        value: 1.0,
        unit: vulcan_graph::Unit::Dimensionless,
    };
    for setting in ["light_power", "bottom_light_power"] {
        assert_eq!(resin.values.get(&name(setting)), Some(&full), "{setting}");
    }
}
