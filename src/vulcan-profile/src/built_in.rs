// SPDX-License-Identifier: AGPL-3.0-only
//! The profiles that come with the program.

use vulcan_graph::{Item, ParamName, ParamType, ParamValues, Value};

use crate::support::STARTING_RULES;
use crate::{Kind, Profile, fields, machines};

/// The name of the Anycubic Photon P1 Max among the built-in machines.
const MACHINE: &str = "Photon P1 Max";

/// The ending of the print files of the Photon P1 Max.
pub(crate) const P1_MAX_ENDING: &str = "pp1m";

/// The Anycubic Photon P1 Max, which comes with the program: the one machine whose print files have
/// been compared with those of its maker's program.
///
/// Sources:
/// - 11520 x 8640 pixels and the mirrored image: the machine list of UVtools and the PrusaSlicer
///   printer definition that UVtools ships.
/// - 285.5 x 214 x 300 mm: the size Anycubic states.
/// - Layers of 0.02 to 0.15 mm: Anycubic's support wiki.
/// - `.pp1m`: the files Anycubic's slicer writes for this machine.
pub fn photon_p1_max() -> Profile {
    let mut machine = Profile::new(Kind::Machine, MACHINE);
    let text = |text: &str| Value::Text(text.to_owned());
    for (setting, value) in [
        ("print_name", text("Anycubic Photon P1 Max")),
        ("size", Value::Point3([285.5, 214.0, 300.0].into())),
        ("pixels_x", Value::Int(11520)),
        ("pixels_y", Value::Int(8640)),
        ("mirrored", Value::Bool(true)),
        ("layer_min", Value::mm(0.02)),
        ("layer_max", Value::mm(0.15)),
        ("file_type", Value::Choice("pwsz".to_owned())),
        ("file_ending", text(P1_MAX_ENDING)),
    ] {
        machine.values.insert(named(setting), value);
    }
    machine
}

/// The built-in profiles of `kind`, in the order they are listed.
pub(crate) fn profiles(kind: Kind) -> Vec<Profile> {
    match kind {
        Kind::Machine => machines::profiles(),
        Kind::Resin => Vec::new(),
        Kind::SupportType => support_types(),
        Kind::SupportRules => vec![starting_rules()],
    }
}

/// The light, medium and heavy support types. The medium one holds the starting values of a type.
///
/// Sources:
/// - Tip, tip depth and trunk: a guide to printing miniatures in resin.
/// - Head length: the same guide's 2 to 2.5 mm.
/// - Feet: the 8 mm foot of Encrust, made smaller for the thinner types.
///
/// No print has tested these values.
fn support_types() -> Vec<Profile> {
    // Tip, head, trunk, foot and foot height, in millimetres.
    [
        ("Light", [0.25, 2.0, 0.8, 4.0, 0.6]),
        ("Medium", [0.35, 2.0, 1.0, 6.0, 0.8]),
        ("Heavy", [0.45, 2.5, 1.2, 8.0, 1.0]),
    ]
    .map(|(name, sizes)| {
        let mut profile = Profile::new(Kind::SupportType, name);
        for (setting, size) in ["tip", "head", "trunk", "foot", "foot_height"]
            .into_iter()
            .zip(sizes)
        {
            profile.values.insert(named(setting), Value::mm(size));
        }
        profile
    })
    .into()
}

/// The rule list a new Supports step starts with. The last rule picks every island, so that
/// none is left loose.
fn starting_rules() -> Profile {
    let text = |text: &str| Value::Text(text.to_owned());
    let shape = |shape: &str| Value::Choice(shape.to_owned());
    let rules = [
        (
            "lowest",
            vec![
                ("type", text("Heavy")),
                ("shape", shape("vertical")),
                ("join", Value::Bool(false)),
            ],
        ),
        (
            "islands",
            vec![(
                "area_from",
                Value::Number {
                    value: 1.0,
                    unit: vulcan_graph::Unit::SquareMillimetre,
                },
            )],
        ),
        ("overhangs", Vec::new()),
        (
            "edges",
            vec![("type", text("Light")), ("spacing", Value::mm(3.0))],
        ),
        ("islands", vec![("type", text("Light"))]),
    ];
    let types = support_types().into_iter().map(|profile| {
        let mut values = profile.values;
        values.insert(named("name"), Value::Text(profile.name));
        ("type", values)
    });

    let mut list = Profile::new(Kind::SupportRules, STARTING_RULES);
    let rules = rules.into_iter().map(|(kind, given)| {
        let given = given
            .into_iter()
            .map(|(name, value)| (named(name), value))
            .collect();
        (kind, given)
    });
    for (setting, value) in [
        ("rules", items("rules", rules)),
        ("types", items("types", types)),
    ] {
        list.values.insert(named(setting), value);
    }
    list
}

/// The list of the rule list setting `setting` that holds an item of each kind and values given.
fn items<'a>(setting: &str, given: impl Iterator<Item = (&'a str, ParamValues)>) -> Value {
    let ty: &ParamType = &fields(Kind::SupportRules)
        .iter()
        .find(|field| field.def.name.as_str() == setting)
        .expect("a rule list has the setting")
        .def
        .ty;
    let mut list: Vec<Item> = Vec::new();
    for (kind, values) in given {
        let item = ty
            .new_item(&named(kind), &values, &list)
            .expect("a built-in item is valid");
        list.push(item);
    }
    Value::Items(list)
}

fn named(name: &str) -> ParamName {
    ParamName::new(name).expect("a built-in name is valid")
}
