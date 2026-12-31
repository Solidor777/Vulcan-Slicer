// SPDX-License-Identifier: AGPL-3.0-only
//! The kinds of item that describe support types and the rules that place supports.

use vulcan_graph::{ItemKind, ParamDef, ParamName, ParamSchema, Unit, Value};

use crate::fields::{choice, ranged, text, yes_no};
use crate::{Kind, fields};

/// The name of the rule list that comes with the program.
pub const STARTING_RULES: &str = "Starting rules";

/// The tallest height above the model's lowest point a rule can name, in millimetres.
const HIGHEST_MM: f64 = 10_000.0;

/// The largest area a rule can name, in square millimetres.
const LARGEST_MM2: f64 = 1_000_000.0;

/// The kind of item that is a support type: its name, then every setting of a support type.
pub fn type_item() -> ItemKind {
    let name = text("name", "Name", "", "The name rules look the type up by.");
    let settings = fields(Kind::SupportType)
        .iter()
        .map(|field| field.def.clone());
    item(
        "type",
        "Support type",
        [name.def].into_iter().chain(settings).collect(),
    )
}

/// The kinds of rule, one for each kind of spot a rule can pick.
pub fn rule_items() -> Vec<ItemKind> {
    let angle = |name: &str, label: &str, start: f64, help: &str| {
        let limits = [1.0_f64.to_radians(), 90.0_f64.to_radians()];
        ranged(name, label, Unit::Radian, limits, start.to_radians(), help).def
    };
    let angles = || {
        [
            angle(
                "angle_from",
                "Angle from",
                45.0,
                "The smaller lean from the vertical of the surfaces picked.",
            ),
            angle(
                "angle_to",
                "Angle to",
                90.0,
                "The larger lean from the vertical of the surfaces picked.",
            ),
        ]
    };
    let of = choice(
        "of",
        "Rim of",
        &[
            ("overhangs", "Overhangs"),
            ("islands", "Islands"),
            ("both", "Both"),
        ],
        "What the edges are the rim of.",
    );
    vec![
        rule("islands", "Islands", Vec::new(), true),
        rule("lowest", "Lowest points", Vec::new(), false),
        rule("overhangs", "Overhangs", angles().to_vec(), true),
        rule(
            "edges",
            "Edges",
            [of.def].into_iter().chain(angles()).collect(),
            true,
        ),
        rule("painted", "Painted area", Vec::new(), false),
    ]
}

/// A kind of rule: the settings `own` to it, the limits on a spot and what is put there.
fn rule(id: &str, label: &str, own: Vec<ParamDef>, has_area: bool) -> ItemKind {
    let limit = |name: &str, label: &str, unit, most: f64, help: &str| {
        ranged(name, label, unit, [0.0, most], 0.0, help).def
    };
    let mut params = own;
    params.push(limit(
        "height_from",
        "Height from",
        Unit::Millimetre,
        HIGHEST_MM,
        "The lowest height above the model's lowest point.",
    ));
    params.push(limit(
        "height_to",
        "Height to",
        Unit::Millimetre,
        HIGHEST_MM,
        "The highest height above the model's lowest point, or 0 for no limit.",
    ));
    if has_area {
        params.push(limit(
            "area_from",
            "Area from",
            Unit::SquareMillimetre,
            LARGEST_MM2,
            "The smallest area of a spot.",
        ));
        params.push(limit(
            "area_to",
            "Area to",
            Unit::SquareMillimetre,
            LARGEST_MM2,
            "The largest area of a spot, or 0 for no limit.",
        ));
    }
    let mut shapes = vec![
        ("vertical", "Vertical"),
        ("angled", "Angled"),
        ("tree", "Tree"),
    ];
    if matches!(id, "islands" | "overhangs" | "painted") {
        shapes.push(("fin", "Fin"));
    }
    let mut shape = choice(
        "shape",
        "Shape",
        &shapes,
        "How a support gets from its tip down.",
    )
    .def;
    shape.default = Some(Value::Choice("tree".to_owned()));
    params.extend([
        text(
            "type",
            "Type",
            "Medium",
            "Sets the sizes of tip, trunk and foot.",
        )
        .def,
        shape,
        ranged(
            "lean",
            "Lean",
            Unit::Radian,
            [5.0_f64.to_radians(), 60.0_f64.to_radians()],
            45.0_f64.to_radians(),
            "How far an angled trunk leans from the vertical.",
        )
        .def,
        ranged(
            "spacing",
            "Spacing",
            Unit::Millimetre,
            [0.5, 50.0],
            4.0,
            "How far apart the tips are put.",
        )
        .def,
        yes_no(
            "join",
            "Join earlier supports",
            true,
            "Whether trees may run into thicker supports of earlier rules.",
        )
        .def,
    ]);
    item(id, label, params)
}

fn item(id: &str, label: &str, params: Vec<ParamDef>) -> ItemKind {
    ItemKind {
        id: ParamName::new(id).expect("a built-in item kind id is valid"),
        label: label.to_owned(),
        params: ParamSchema::new(params).expect("the built-in item settings are valid"),
    }
}
