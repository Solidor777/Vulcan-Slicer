// SPDX-License-Identifier: AGPL-3.0-only
//! The settings a profile of each kind holds, with their types, limits and roles.

use std::sync::LazyLock;

use vulcan_graph::{ChoiceOption, ParamDef, ParamName, ParamType, Unit, Value};

/// What a profile describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A printer.
    Machine,
    /// A resin on one printer.
    Resin,
}

impl Kind {
    /// The word that names the kind in a profile file.
    pub(crate) fn token(self) -> &'static str {
        match self {
            Kind::Machine => "machine",
            Kind::Resin => "resin",
        }
    }
}

/// The part of a resin profile a setting is shown in.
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
}

/// One setting of a profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// The setting's name, type, limits and texts. The default is what a new profile holds.
    pub def: ParamDef,
    /// Where a resin setting is shown; none for a machine setting and for the machine's name.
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
            _ => false,
        }
    }
}

/// The settings of a profile of `kind`, in display order.
pub fn fields(kind: Kind) -> &'static [Field] {
    static MACHINE: LazyLock<Vec<Field>> = LazyLock::new(machine_fields);
    static RESIN: LazyLock<Vec<Field>> = LazyLock::new(resin_fields);
    match kind {
        Kind::Machine => &MACHINE,
        Kind::Resin => &RESIN,
    }
}

/// The longest text a setting holds, in characters.
const TEXT_CHARS: usize = 255;

fn field(name: &str, label: &str, ty: ParamType, default: Value, help: &str) -> Field {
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
    let ty = ParamType::Number {
        unit,
        min: 0.0,
        max,
    };
    let start = Value::Number { value: start, unit };
    field(name, label, ty, start, help)
}

fn whole(name: &str, label: &str, min: i64, max: i64, start: i64, help: &str) -> Field {
    let ty = ParamType::Int { min, max };
    field(name, label, ty, Value::Int(start), help)
}

fn text(name: &str, label: &str, start: &str, help: &str) -> Field {
    let ty = ParamType::Text {
        multiline: false,
        max_chars: TEXT_CHARS,
    };
    field(name, label, ty, Value::Text(start.to_owned()), help)
}

/// A choice among `options`, each an id and its text. The first is where it starts.
fn choice(name: &str, label: &str, options: &[(&str, &str)], help: &str) -> Field {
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

fn yes_no(name: &str, label: &str, start: bool, help: &str) -> Field {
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

/// The settings of a machine. A new machine starts from the screen and height of the built-in one.
fn machine_fields() -> Vec<Field> {
    let layer = |name: &str, label: &str, start: f64, help: &str| {
        number(name, label, Unit::Millimetre, 1.0, start, help)
    };
    let pixels = |name: &str, label: &str, start: i64, help: &str| {
        whole(name, label, 1, 100_000, start, help)
    };
    vec![
        text("maker", "Maker", "", "Who makes the machine."),
        field(
            "size",
            "Build size",
            ParamType::Point3,
            Value::Point3([285.5, 214.0, 300.0].into()),
            "The width, depth and height that can be printed, in millimetres.",
        ),
        pixels("pixels_x", "Pixels across", 11520, "The screen's width."),
        pixels("pixels_y", "Pixels deep", 8640, "The screen's depth."),
        yes_no(
            "mirrored",
            "Image mirrored",
            true,
            "Whether a layer is flipped left to right for the screen.",
        ),
        layer(
            "layer_min",
            "Thinnest layer",
            0.02,
            "The smallest layer height.",
        ),
        layer(
            "layer_max",
            "Thickest layer",
            0.15,
            "The largest layer height.",
        ),
        choice(
            "format",
            "File format",
            &[("pp1m", ".pp1m")],
            "The print file the machine reads.",
        ),
    ]
}

/// The settings of a resin.
fn resin_fields() -> Vec<Field> {
    let seconds = |name: &str, label: &str, max: f64, help: &str| {
        number(name, label, Unit::Second, max, 0.0, help)
    };
    let layers = |name: &str, label: &str, help: &str| whole(name, label, 0, 200, 0, help);

    let mut exposure = vec![
        needed(number(
            "layer_height",
            "Layer height",
            Unit::Millimetre,
            0.3,
            0.0,
            "The thickness of each layer.",
        )),
        needed(seconds(
            "exposure",
            "Exposure",
            600.0,
            "How long a normal layer is lit.",
        )),
        needed(seconds(
            "bottom_exposure",
            "Bottom exposure",
            600.0,
            "How long a bottom layer is lit.",
        )),
        layers(
            "bottom_layers",
            "Bottom layers",
            "How many first layers get the bottom values.",
        ),
        layers(
            "transition_layers",
            "Transition layers",
            "How many layers step from the bottom exposure to the normal one.",
        ),
        text(
            "values_from",
            "From",
            "",
            "Where the exposure values come from.",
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
        for (stage, stage_label) in [(1, ""), (2, "second ")] {
            let name = format!("{prefix}_lift_{stage}");
            let label = title(&format!("{stage_label}lift"));
            let distance = number(
                &name,
                &label,
                Unit::Millimetre,
                50.0,
                0.0,
                "How far the plate moves in this stage.",
            );
            let speed = speed(
                format!("{name}_speed"),
                &format!("{label} speed"),
                "How fast the plate moves in this stage.",
            );
            if stage == 1 {
                movement.extend([distance, speed].map(needed));
            } else {
                movement.extend([distance, speed]);
            }
        }
        let first_down = speed(
            format!("{prefix}_return_1_speed"),
            &title("return speed"),
            "How fast the plate comes down. With a second lift, over the first part of the way.",
        );
        movement.push(needed(first_down));
        movement.push(speed(
            format!("{prefix}_return_2_speed"),
            &title("second return speed"),
            "How fast the plate comes down over the last part of the way, after a second lift.",
        ));
        for (rest, label, help) in [
            (
                "rest_before_exposure",
                "rest before exposure",
                "The wait before the light goes on.",
            ),
            (
                "rest_before_lift",
                "rest before lift",
                "The wait after the light goes off.",
            ),
            (
                "rest_after_lift",
                "rest after lift",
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
            "Smooth gives a pixel the grey of the share of it that is covered.",
        ),
        whole(
            "faintest_grey",
            "Faintest grey",
            0,
            255,
            0,
            "Any lit pixel gets at least this grey.",
        ),
        number(
            "blur",
            "Blur",
            Unit::Millimetre,
            0.5,
            0.0,
            "How far the edge is softened.",
        ),
        yes_no(
            "smooth_between_layers",
            "Smooth between layers",
            false,
            "Averages several cuts inside each layer. Slicing is slower.",
        ),
    ];

    let density = number(
        "density",
        "Density",
        Unit::GramPerMillilitre,
        5.0,
        0.0,
        "The weight of one millilitre of resin.",
    );
    let mut resin = vec![
        Field {
            zero_is_empty: true,
            ..density
        },
        number(
            "vat_temperature",
            "Vat temperature",
            Unit::Celsius,
            80.0,
            20.0,
            "The temperature the vat is heated to.",
        ),
        text(
            "resin_type",
            "Resin type",
            "standard resin normal",
            "The type of resin.",
        ),
        text("film", "Film", "", "The film in the vat."),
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

    let machine = text("machine", "Machine", "", "The machine the resin is for.");
    let mut all = exposure;
    all.extend(movement);
    all.extend(anti_aliasing);
    all.extend(resin);
    all.push(machine);
    all
}
