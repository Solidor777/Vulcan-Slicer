// SPDX-License-Identifier: AGPL-3.0-only
//! The settings a profile of each kind holds, with their types, limits and roles.

use std::sync::LazyLock;

use vulcan_graph::{ChoiceOption, ItemKind, ParamDef, ParamName, ParamType, Unit, Value};

use crate::machines::LAYER_MM;
use crate::support::{rule_items, type_item};

/// What a profile describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A printer.
    Machine,
    /// A resin on one printer.
    Resin,
    /// The sizes of a support.
    SupportType,
    /// A list of rules that say where supports go.
    SupportRules,
}

impl Kind {
    /// Every kind, in the order of the variants.
    pub(crate) const ALL: [Kind; 4] = [
        Kind::Machine,
        Kind::Resin,
        Kind::SupportType,
        Kind::SupportRules,
    ];

    /// The word that names the kind in a profile file.
    pub(crate) fn token(self) -> &'static str {
        match self {
            Kind::Machine => "machine",
            Kind::Resin => "resin",
            Kind::SupportType => "support-type",
            Kind::SupportRules => "support-rules",
        }
    }
}

/// The part of a profile a setting is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// How long each layer is lit.
    Exposure,
    /// How the plate moves between layers.
    Movement,
    /// How the edges of a layer are drawn.
    AntiAliasing,
    /// The resin itself.
    Resin,
    /// The sizes of a support type.
    Size,
    /// The settings of a support type that are changed less often.
    More,
    /// The forces a machine should not pass.
    Limits,
    /// The settings of the fins of a support type.
    Fin,
    /// The print files a machine reads.
    PrintFile,
}

/// One setting of a profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// The setting's name, type, limits and texts. The default is what a new profile holds.
    pub def: ParamDef,
    /// The heading the setting is shown under; none for a setting under no heading.
    pub group: Option<Group>,
    /// Whether the right value of a resin setting depends on the machine.
    pub of_machine: bool,
    /// Whether a value of 0 means that the setting is not filled in.
    pub zero_is_empty: bool,
    /// Whether the setting has to be filled in. The speeds of the second stage also have to be
    /// when the second lift is not 0, which [`Profile::missing`](crate::Profile::missing) tells.
    pub needed: bool,
}

impl Field {
    /// Whether `value` leaves this setting not filled in.
    pub(crate) fn is_empty(&self, value: &Value) -> bool {
        match value {
            Value::Number { value, .. } => self.zero_is_empty && *value == 0.0,
            Value::Text(text) => {
                text.is_empty()
                    && matches!(&self.def.default, Some(Value::Text(start)) if start.is_empty())
            }
            Value::Choice(choice) => choice.is_empty(),
            Value::Int(int) => self.zero_is_empty && *int == 0,
            Value::Point3(size) => self.zero_is_empty && size.min_element() <= 0.0,
            _ => false,
        }
    }
}

/// The settings of a profile of `kind`, in display order.
pub fn fields(kind: Kind) -> &'static [Field] {
    static MACHINE: LazyLock<Vec<Field>> = LazyLock::new(machine_fields);
    static RESIN: LazyLock<Vec<Field>> = LazyLock::new(resin_fields);
    static SUPPORT_TYPE: LazyLock<Vec<Field>> = LazyLock::new(support_type_fields);
    static SUPPORT_RULES: LazyLock<Vec<Field>> = LazyLock::new(support_rules_fields);
    match kind {
        Kind::Machine => &MACHINE,
        Kind::Resin => &RESIN,
        Kind::SupportType => &SUPPORT_TYPE,
        Kind::SupportRules => &SUPPORT_RULES,
    }
}

/// The longest text a setting holds, in characters.
const TEXT_CHARS: usize = 255;

pub(crate) fn field(name: &str, label: &str, ty: ParamType, default: Value, help: &str) -> Field {
    Field {
        def: ParamDef {
            name: ParamName::new(name).expect("a built-in setting name is valid"),
            label: label.to_owned(),
            ty,
            default: Some(default),
            help: help.to_owned(),
        },
        group: None,
        of_machine: false,
        zero_is_empty: false,
        needed: false,
    }
}

fn number(name: &str, label: &str, unit: Unit, max: f64, start: f64, help: &str) -> Field {
    ranged(name, label, unit, [0.0, max], start, help)
}

/// A number from the first of `limits` to the second.
pub(crate) fn ranged(
    name: &str,
    label: &str,
    unit: Unit,
    [min, max]: [f64; 2],
    start: f64,
    help: &str,
) -> Field {
    let ty = ParamType::Number { unit, min, max };
    let start = Value::Number { value: start, unit };
    field(name, label, ty, start, help)
}

pub(crate) fn whole(name: &str, label: &str, min: i64, max: i64, start: i64, help: &str) -> Field {
    let ty = ParamType::Int { min, max };
    field(name, label, ty, Value::Int(start), help)
}

pub(crate) fn text(name: &str, label: &str, start: &str, help: &str) -> Field {
    let ty = ParamType::Text {
        multiline: false,
        max_chars: TEXT_CHARS,
    };
    field(name, label, ty, Value::Text(start.to_owned()), help)
}

/// A choice among `options`, each an id and its text. The first is where it starts.
pub(crate) fn choice(name: &str, label: &str, options: &[(&str, &str)], help: &str) -> Field {
    let ty = ParamType::Choice {
        options: options
            .iter()
            .map(|&(id, label)| ChoiceOption {
                id: id.to_owned(),
                label: label.to_owned(),
            })
            .collect(),
    };
    field(
        name,
        label,
        ty,
        Value::Choice(options[0].0.to_owned()),
        help,
    )
}

pub(crate) fn yes_no(name: &str, label: &str, start: bool, help: &str) -> Field {
    field(name, label, ParamType::Bool, Value::Bool(start), help)
}

/// Marks a setting that has to be filled in.
fn needed(field: Field) -> Field {
    Field {
        zero_is_empty: true,
        needed: true,
        ..field
    }
}

/// The settings of a machine. A new machine states no name in print files, size, pixels or file
/// kind. It mirrors the image, as every built-in machine does, and takes the layer range of the
/// built-in machines whose maker's is not known.
fn machine_fields() -> Vec<Field> {
    let layer = |name: &str, label: &str, start: f64, help: &str| {
        number(name, label, Unit::Millimetre, 1.0, start, help)
    };
    let pixels =
        |name: &str, label: &str, help: &str| needed(whole(name, label, 0, 100_000, 0, help));
    let limit = |name: &str, label: &str, start: f64, help: &str| Field {
        group: Some(Group::Limits),
        ..ranged(name, label, Unit::Newton, [0.1, 1000.0], start, help)
    };
    let print_file = |field: Field| Field {
        group: Some(Group::PrintFile),
        ..field
    };
    let mut version = choice(
        "file_version",
        "Version",
        &[("1", "1"), ("516", "516"), ("517", "517"), ("518", "518")],
        "Needed only for the older Anycubic print files.",
    );
    version.def.default = Some(Value::Choice("517".to_owned()));
    vec![
        needed(text(
            "print_name",
            "Printer code",
            "",
            "The printer's name, as written into print files.",
        )),
        needed(field(
            "size",
            "Build size",
            ParamType::Point3,
            Value::Point3(Default::default()),
            "The width, depth and height that can be printed, in millimetres.",
        )),
        pixels(
            "pixels_x",
            "Pixels across",
            "Dots across the printer's screen, left to right.",
        ),
        pixels(
            "pixels_y",
            "Pixels deep",
            "Dots across the printer's screen, front to back.",
        ),
        yes_no(
            "mirrored",
            "Image mirrored",
            true,
            "Flips each layer left to right, for a screen that shows it mirrored.",
        ),
        layer(
            "layer_min",
            "Thinnest layer",
            LAYER_MM[0],
            "The thinnest layer allowed. Except for the Photon P1 Max, this range is ours, not the maker's.",
        ),
        layer(
            "layer_max",
            "Thickest layer",
            LAYER_MM[1],
            "The thickest layer allowed. Except for the Photon P1 Max, this range is ours, not the maker's.",
        ),
        limit(
            "peel_limit",
            "Peel force limit",
            30.0,
            "Layers that pull harder than this as they come off the film are warned about. Not tested on this printer.",
        ),
        limit(
            "cup_limit",
            "Suction cup limit",
            10.0,
            "Hollows that stick to the film (suction cups) and pull harder than this are warned about. Not tested on this printer.",
        ),
        print_file(needed(choice(
            "file_type",
            "Type",
            &[
                ("", "Not chosen"),
                ("pwsz", "Anycubic, newer"),
                ("anycubic", "Anycubic, older"),
                ("goo", ".goo"),
                ("ctb", ".ctb"),
                ("sl1", ".sl1"),
                ("cxdlp", ".cxdlp"),
                ("cxdlpv4", ".cxdlpv4"),
            ],
            "The kind of print file the printer reads.",
        ))),
        print_file(text(
            "file_ending",
            "Ending",
            "",
            "The letters after the dot in the printer's print files.",
        )),
        print_file(version),
        print_file(choice(
            "times_in_layer",
            "Times per layer",
            &[
                ("automatic", "Automatic"),
                ("one", "One time only"),
                ("again", "Light again"),
                ("second", "Second picture"),
                ("grey", "Darker grey"),
            ],
            "How the printer gives parts of a layer different times. Automatic picks what its files allow.",
        )),
    ]
}

/// The settings of a support type. A new type holds the sizes of a medium support.
fn support_type_fields() -> Vec<Field> {
    let size = |name: &str, label: &str, limits: [f64; 2], start: f64, help: &str| Field {
        group: Some(Group::Size),
        ..ranged(name, label, Unit::Millimetre, limits, start, help)
    };
    let more = |field: Field| Field {
        group: Some(Group::More),
        ..field
    };
    let fin = |field: Field| Field {
        group: Some(Group::Fin),
        ..field
    };
    vec![
        size(
            "tip",
            "Tip across",
            [0.05, 2.0],
            0.35,
            "A starting value, not yet tested by a print.",
        ),
        size(
            "tip_depth",
            "Tip depth",
            [0.0, 1.0],
            0.07,
            "How far the tip reaches into the model. Deeper holds better and leaves a bigger mark.",
        ),
        size(
            "head",
            "Head length",
            [0.5, 10.0],
            2.0,
            "Length of the thin end between the tip and the main stem.",
        ),
        size(
            "trunk",
            "Trunk across",
            [0.2, 5.0],
            1.0,
            "How thick the main stem is. Thicker is stronger and leaves more to remove.",
        ),
        size(
            "foot",
            "Foot across",
            [0.5, 30.0],
            6.0,
            "How wide a support is where it stands. Wider sticks better to the plate.",
        ),
        size(
            "foot_height",
            "Foot height",
            [0.1, 5.0],
            0.8,
            "How tall the thick base of a support is.",
        ),
        more(ranged(
            "widest_trunk",
            "Widest trunk",
            Unit::Millimetre,
            [0.2, 10.0],
            3.0,
            "How thick the shared stem of a tree support may grow.",
        )),
        more(whole(
            "most_tips",
            "Tips per trunk",
            1,
            100,
            6,
            "The most tips one stem of a tree support can carry.",
        )),
        more(ranged(
            "distance",
            "Model clearance",
            Unit::Millimetre,
            [0.0, 5.0],
            0.6,
            "How far supports stay from the model, so they do not fuse to it.",
        )),
        more(ranged(
            "steepest_lean",
            "Steepest lean",
            Unit::Radian,
            [5.0_f64.to_radians(), 60.0_f64.to_radians()],
            45.0_f64.to_radians(),
            "How far a support may lean from straight up. More reaches more places but is weaker.",
        )),
        more(yes_no(
            "small_pillars",
            "Small pillars",
            true,
            "Puts thin supports on the model itself where there is no way down to the plate.",
        )),
        fin(yes_no(
            "tines",
            "Tines",
            true,
            "Small teeth along a fin (a thin wall support) hold the model. Without them the whole edge does: stronger, but more to sand.",
        )),
        fin(ranged(
            "gap",
            "Gap",
            Unit::Millimetre,
            [0.1, 5.0],
            0.6,
            "Space between a fin (a thin wall support) and the model.",
        )),
        fin(ranged(
            "tine_distance",
            "Tine distance",
            Unit::Millimetre,
            [0.5, 50.0],
            4.0,
            "How far apart the teeth are; never farther than the fins are from each other.",
        )),
    ]
}

/// The most rules, and the most types, a rule list holds.
const MOST_ITEMS: usize = 100;

/// The settings of a rule list: the rules, and the types they name, so that its file is all
/// another person needs.
fn support_rules_fields() -> Vec<Field> {
    let items = |name: &str, label: &str, kinds: Vec<ItemKind>, help: &str| {
        let ty = ParamType::Items {
            kinds,
            max_len: MOST_ITEMS,
        };
        field(name, label, ty, Value::Items(Vec::new()), help)
    };
    vec![
        items(
            "rules",
            "Rules",
            rule_items(),
            "Where supports (thin struts that hold the model up) go, from the first rule to the last.",
        ),
        items(
            "types",
            "Support types",
            vec![type_item()],
            "The support sizes the rules use.",
        ),
    ]
}

/// The settings of a resin.
fn resin_fields() -> Vec<Field> {
    let seconds = |name: &str, label: &str, max: f64, help: &str| {
        number(name, label, Unit::Second, max, 0.0, help)
    };
    let layers = |name: &str, label: &str, help: &str| whole(name, label, 0, 200, 0, help);
    // A share of full light, which the window shows as a percentage.
    let light = |name: &str, label: &str, help: &str| {
        ranged(name, label, Unit::Dimensionless, [0.01, 1.0], 1.0, help)
    };

    let mut exposure = vec![
        needed(number(
            "layer_height",
            "Layer height",
            Unit::Millimetre,
            0.3,
            0.0,
            "How thick each layer is. Thinner looks smoother and prints slower.",
        )),
        needed(seconds(
            "exposure",
            "Exposure",
            600.0,
            "How long a normal layer is lit so that it hardens; bottom and transition layers have their own times. Too short, layers come apart; too long, details swell.",
        )),
        needed(seconds(
            "bottom_exposure",
            "Bottom exposure",
            600.0,
            "How long the first layers are lit. Longer makes the print stick to the plate.",
        )),
        light(
            "light_power",
            "Light power",
            "How much of the time the light is on while a normal layer is lit. Less than full needs a longer exposure. The printer switches the light on and off very quickly for this.",
        ),
        light(
            "bottom_light_power",
            "Bottom light power",
            "How much of the time the light is on while a bottom layer is lit. Less than full needs a longer exposure. The printer switches the light on and off very quickly for this.",
        ),
        Field {
            zero_is_empty: true,
            ..seconds(
                "support_exposure",
                "Support exposure",
                600.0,
                "How long supports are lit in each normal layer. Longer makes them stronger. Empty: as long as the model.",
            )
        },
        // The start value is the grey that gives half the light at a gamma of 3, the start value
        // of the dose model of UVtools (AGPL-3.0, "Copyright (c) 2020-2026 PTRTECH"),
        // `OperationCalibrateExposureFinder.cs`.
        whole(
            "half_grey",
            "Half-time grey",
            1,
            254,
            202,
            "Used by Darker grey: the grey, from 1 to 254, that hardens resin as much as white does in half the time. A higher number draws parts with less time brighter.",
        ),
        layers(
            "bottom_layers",
            "Bottom layers",
            "How many first layers are lit longer to stick to the plate; 0 for none.",
        ),
        layers(
            "transition_layers",
            "Transition layers",
            "Layers after the bottom ones whose light time steps down to normal; 0 changes at once.",
        ),
        text(
            "values_from",
            "From",
            "",
            "Where these light times come from.",
        ),
    ];

    let mut movement = Vec::new();
    for (prefix, kind) in [("bottom", "Bottom "), ("normal", "")] {
        let title = |words: &str| {
            let mut label = format!("{kind}{words}");
            label[..1].make_ascii_uppercase();
            label
        };
        let speed = |name: String, label: &str, help: &str| {
            number(&name, label, Unit::MillimetrePerSecond, 30.0, 0.0, help)
        };
        for (stage, distance_help) in [
            (
                1,
                "How far the plate rises after a layer, to pull it off the film (the clear sheet under the resin).",
            ),
            (
                2,
                "How much farther the plate then rises in a second step. 0 leaves stage 2 out.",
            ),
        ] {
            let name = format!("{prefix}_lift_{stage}");
            let label = title(&format!("lift distance stage {stage}"));
            let distance = number(&name, &label, Unit::Millimetre, 50.0, 0.0, distance_help);
            let speed = speed(
                format!("{name}_speed"),
                &title(&format!("lift speed stage {stage}")),
                "How fast the plate rises in this stage. Too fast can tear the print.",
            );
            if stage == 1 {
                movement.extend([distance, speed].map(needed));
            } else {
                movement.extend([distance, speed]);
            }
        }
        let first_down = speed(
            format!("{prefix}_return_1_speed"),
            &title("return speed stage 1"),
            "How fast the plate comes back down; with two lift stages, the first part.",
        );
        movement.push(needed(first_down));
        movement.push(speed(
            format!("{prefix}_return_2_speed"),
            &title("return speed stage 2"),
            "How fast the plate comes down in the last part, with two lift stages.",
        ));
        for (rest, label, help) in [
            (
                "rest_before_exposure",
                "pre-exposure rest",
                "The wait before the light goes on.",
            ),
            (
                "rest_before_lift",
                "pre-lift rest",
                "The wait after the light goes off.",
            ),
            (
                "rest_after_lift",
                "post-lift rest",
                "The wait at the top of the lift.",
            ),
        ] {
            let mut label = format!("{kind}{label}");
            label[..1].make_ascii_uppercase();
            movement.push(seconds(&format!("{prefix}_{rest}"), &label, 60.0, help));
        }
    }

    let mut anti_aliasing = vec![
        choice(
            "edges",
            "Edges",
            &[("smooth", "Smooth"), ("off", "Off")],
            "Smooth uses grey pixels at the edges to hide the steps (anti-aliasing).",
        ),
        whole(
            "faintest_grey",
            "Faintest grey",
            0,
            255,
            0,
            "Grey edge pixels are made at least this bright, so they still harden. 0 changes none.",
        ),
        number(
            "blur",
            "Blur",
            Unit::Millimetre,
            0.5,
            0.0,
            "Blurs edges to hide the pixel steps. Too much loses fine detail; 0 is off.",
        ),
        yes_no(
            "smooth_between_layers",
            "Smooth between layers",
            false,
            "Softens the steps between layers. Slicing takes longer.",
        ),
    ];

    let density = number(
        "density",
        "Density",
        Unit::GramPerMillilitre,
        5.0,
        0.0,
        "How heavy the resin is for its volume, used to show the weight. Empty shows none.",
    );
    let price = number(
        "price",
        "Price per litre",
        Unit::MoneyPerLitre,
        100_000.0,
        0.0,
        "In your own currency; empty shows no price.",
    );
    let mut resin = vec![
        Field {
            zero_is_empty: true,
            ..density
        },
        Field {
            zero_is_empty: true,
            ..price
        },
        number(
            "vat_temperature",
            "Vat temperature",
            Unit::Celsius,
            80.0,
            20.0,
            "How warm the resin tray is kept.",
        ),
        text(
            "resin_type",
            "Type",
            "standard resin normal",
            "The kind of resin, written into print files that have a place for it.",
        ),
        text(
            "film",
            "Film",
            "",
            "The film (the clear sheet under the resin) these values are for. Goes into newer Anycubic files; may be empty.",
        ),
        text("maker", "Maker", "", "Who makes the resin."),
    ];

    for (group, list) in [
        (Group::Exposure, &mut exposure),
        (Group::Movement, &mut movement),
        (Group::AntiAliasing, &mut anti_aliasing),
        (Group::Resin, &mut resin),
    ] {
        for field in list {
            field.group = Some(group);
            field.of_machine = group != Group::Resin
                && !matches!(field.def.name.as_str(), "layer_height" | "values_from");
        }
    }

    let machine = text("machine", "Printer", "", "The printer the resin is for.");
    let mut all = exposure;
    all.extend(movement);
    all.extend(anti_aliasing);
    all.extend(resin);
    all.push(machine);
    all
}
