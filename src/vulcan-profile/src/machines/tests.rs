// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the built-in machines and of what the settings of types and rules offer.

use std::collections::BTreeSet;
use std::path::Path;

use vulcan_graph::{ParamType, Value};

use crate::support::rule_items;
use crate::{Kind, Library, MachineValues, Profile, maker, start_values};

/// The built-in profiles of `kind`.
fn built_in(kind: Kind) -> Vec<Profile> {
    // Opening reads the folder only, so a folder that does not exist holds the built-in ones.
    Library::open(Path::new("no-such-folder"))
        .all(kind)
        .to_vec()
}

/// The endings of the files of each file type.
const ENDINGS: [(&str, &[&str]); 5] = [
    ("pwsz", &["pp1m", "pp1", "pm4u", "pm7", "pm7m", "pwsz"]),
    (
        "anycubic",
        &[
            "pws", "pw0", "pwx", "dlp", "dl2p", "pwmo", "pm3n", "pm4n", "pwma", "pwms", "pmsq",
            "pwmx", "pmx2", "pwmb", "px6s", "pm3", "pm3m", "pm3r", "pm5", "pm5s", "m5sp",
        ],
    ),
    ("goo", &["goo", "prz"]),
    ("ctb", &["ctb"]),
    ("sl1", &["sl1", "sl1s"]),
];

/// The machines whose pixels both of the source's lists give as longer in depth than in width.
const LONG_PIXELS: [&str; 9] = [
    "Anycubic Photon Mono M5",
    "Anycubic Photon Mono M5s",
    "Anycubic Photon Mono M5s Pro",
    "Anycubic Photon Mono M7",
    "Anycubic Photon Mono M7 Pro",
    "Anycubic Photon P1",
    "Elegoo Saturn 3",
    "Elegoo Saturn 3 Ultra",
    "Elegoo Saturn 4",
];

#[test]
fn every_machine_is_a_valid_profile_and_only_the_listed_have_long_pixels() {
    let machines = built_in(Kind::Machine);
    assert_eq!(machines.len(), 65);
    let names: BTreeSet<&str> = machines
        .iter()
        .map(|machine| machine.name.as_str())
        .collect();
    assert_eq!(names.len(), machines.len());

    for machine in &machines {
        assert_eq!(Profile::from_text(&machine.to_text()).as_ref(), Ok(machine));
        let values = MachineValues::of(machine);
        let [across, deep] = values.pixel_mm();
        let square = (across / deep - 1.0).abs() < 0.02;
        assert_eq!(
            square,
            !LONG_PIXELS.contains(&values.name.as_str()),
            "{}",
            values.name
        );
        let belongs = ENDINGS.iter().any(|(file_type, endings)| {
            *file_type == values.file_type && endings.contains(&values.file_ending.as_str())
        });
        assert!(belongs, "{}", values.name);
    }
}

#[test]
fn the_p1_max_stands_among_the_anycubic_machines() {
    let machines = built_in(Kind::Machine);
    let at = machines
        .iter()
        .position(|machine| machine.name == "Photon P1 Max")
        .expect("the P1 Max is built in");
    assert_eq!(machines[at - 1].name, "Anycubic Photon P1");
    assert_eq!(machines[at + 1].name, "Anycubic Photon S");
    let p1_max = MachineValues::of(&machines[at]);
    assert_eq!(p1_max.file_type, "pwsz");
    assert_eq!(p1_max.file_ending, "pp1m");

    for machine in &machines {
        assert!(maker(&machine.name).is_some(), "{}", machine.name);
    }
}

#[test]
fn a_changed_printer_keeps_the_start_values_of_its_model() {
    let machines = built_in(Kind::Machine);
    let found = machines
        .iter()
        .find(|machine| machine.name == "Peopoly Phenom XXL");
    let mut own = found.expect("the Phenom XXL is built in").clone();
    own.name = "My Peopoly Phenom XXL".to_owned();

    let resin = start_values(&own);

    assert_eq!(resin.value("bottom_lift_1"), Some(&Value::mm(15.0)));
    assert_eq!(resin.value("normal_lift_1"), Some(&Value::mm(14.0)));
}

#[test]
fn only_rules_for_areas_offer_fins() {
    let offering: Vec<String> = rule_items()
        .iter()
        .filter(|rule| {
            rule.params.defs().iter().any(|def| {
                def.name.as_str() == "shape"
                    && matches!(&def.ty, ParamType::Choice { options }
                        if options.iter().any(|option| option.id == "fin"))
            })
        })
        .map(|rule| rule.id.as_str().to_owned())
        .collect();

    assert_eq!(offering, ["islands", "overhangs", "painted"]);
}

#[test]
fn a_type_starts_with_tines_and_a_gap() {
    let types = built_in(Kind::SupportType);
    for name in ["Light", "Medium", "Heavy"] {
        let found = types.iter().find(|profile| profile.name == name);
        let support_type = found.expect("a built-in type");
        assert_eq!(support_type.value("tines"), Some(&Value::Bool(true)));
        assert_eq!(support_type.value("gap"), Some(&Value::mm(0.6)));
        assert_eq!(support_type.value("tine_distance"), Some(&Value::mm(4.0)));
    }
}
