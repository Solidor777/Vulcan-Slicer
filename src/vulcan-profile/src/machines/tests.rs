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
const ENDINGS: [(&str, &[&str]); 7] = [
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
    ("cxdlp", &["cxdlp"]),
    ("cxdlpv4", &["cxdlpv4"]),
];

/// The machines whose pixels both of the source's lists give as longer in depth than in width.
const LONG_PIXELS: [&str; 10] = [
    "Anycubic Photon Mono M5",
    "Anycubic Photon Mono M5s",
    "Anycubic Photon Mono M5s Pro",
    "Anycubic Photon Mono M7",
    "Anycubic Photon Mono M7 Pro",
    "Anycubic Photon P1",
    "Creality Halot X1",
    "Elegoo Saturn 3",
    "Elegoo Saturn 3 Ultra",
    "Elegoo Saturn 4",
];

#[test]
fn every_machine_is_a_valid_profile_and_only_the_listed_have_long_pixels() {
    let machines = built_in(Kind::Machine);
    assert_eq!(machines.len(), 78);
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

/// One printer of Creality: the model, the name in print files, the kind of file, the pixels, the
/// size and whether the image is mirrored.
type Halot = (
    &'static str,
    &'static str,
    &'static str,
    [u32; 2],
    [f64; 3],
    bool,
);

/// Creality's printers that read `.cxdlp` and `.cxdlpv4` files. The kind of file is also its
/// ending; the size is in millimetres.
#[rustfmt::skip]
const HALOTS: [Halot; 13] = [
    ("CT-005 Pro", "CT-005", "cxdlp", [3840, 2400], [192.0, 120.0, 250.0], false),
    ("CT-133 Pro", "CT133", "cxdlp", [3840, 2160], [293.76, 165.24, 300.0], false),
    ("Halot Lite", "CL-89L", "cxdlp", [3840, 2400], [192.0, 120.0, 200.0], false),
    ("Halot Mage", "CL-103L", "cxdlpv4", [7680, 4320], [228.096, 128.304, 230.0], true),
    ("Halot Mage Pro", "CL-103", "cxdlpv4", [7680, 4320], [228.096, 128.304, 230.0], true),
    ("Halot Max", "CL-133", "cxdlp", [3840, 2160], [293.76, 165.24, 300.0], false),
    ("Halot One", "CL-60", "cxdlp", [1620, 2560], [81.0, 128.0, 160.0], false),
    ("Halot One Plus", "CL-79", "cxdlp", [4320, 2560], [172.8, 102.4, 160.0], false),
    ("Halot One Pro", "CL-70", "cxdlp", [2560, 2400], [130.56, 122.4, 160.0], false),
    ("Halot Ray", "CL925", "cxdlp", [5760, 3600], [198.14, 123.84, 210.0], false),
    ("Halot Sky", "CL-89", "cxdlp", [3840, 2400], [192.0, 120.0, 200.0], false),
    ("Halot Sky Plus", "CL-92", "cxdlp", [5760, 3600], [198.14, 123.84, 210.0], false),
    ("Halot X1", "HALOT-X1", "cxdlpv4", [15120, 6230], [211.68, 118.37, 200.0], false),
];

#[test]
fn crealitys_printers_have_their_screens_and_files() {
    let machines = built_in(Kind::Machine);
    for (model, print_name, kind, pixels, size_mm, mirrored) in HALOTS {
        let name = format!("Creality {model}");
        let found = machines.iter().find(|machine| machine.name == name);
        let machine = found.unwrap_or_else(|| panic!("{name} is not built in"));
        let values = MachineValues::of(machine);
        assert_eq!(maker(&name), Some("Creality"), "{name}");
        assert_eq!(values.print_name, print_name, "{name}");
        assert_eq!(values.file_type, kind, "{name}");
        assert_eq!(values.file_ending, kind, "{name}");
        assert_eq!(values.pixels, pixels, "{name}");
        assert_eq!(values.size_mm.to_array(), size_mm, "{name}");
        assert_eq!(values.mirrored, mirrored, "{name}");
        assert_eq!(machine.value("layer_min"), Some(&Value::mm(0.01)), "{name}");
        assert_eq!(machine.value("layer_max"), Some(&Value::mm(0.2)), "{name}");
        // A file states this name only, so no other machine may share it.
        let named = machines
            .iter()
            .filter(|machine| MachineValues::of(machine).print_name == print_name);
        assert_eq!(named.count(), 1, "{name}");
    }
}
