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
    let name = text(
        "name",
        "Name",
        "",
        "The name the rules use for these support sizes.",
    );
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
                "Picks surfaces that lean at least this far from upright. 90 is a flat underside.",
            ),
            angle(
                "angle_to",
                "Angle to",
                90.0,
                "Picks surfaces that lean at most this far from upright. 90 is a flat underside.",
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
        "Which edges get supports: of overhangs (parts that stick out), of islands, or both.",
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
        "Only places at least this far above the lowest point of the model.",
    ));
    params.push(limit(
        "height_to",
        "Height to",
        Unit::Millimetre,
        HIGHEST_MM,
        "Only places at most this far above the lowest point of the model; 0 for no limit.",
    ));
    if has_area {
        params.push(limit(
            "area_from",
            "Area from",
            Unit::SquareMillimetre,
            LARGEST_MM2,
            "Only places at least this large.",
        ));
        params.push(limit(
            "area_to",
            "Area to",
            Unit::SquareMillimetre,
            LARGEST_MM2,
            "Only places at most this large; 0 for no limit.",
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
        "Straight, leaning, branching like a tree, or a thin wall (fin).",
    )
    .def;
    shape.default = Some(Value::Choice("tree".to_owned()));
    params.extend([
        text(
            "type",
            "Type",
            "Medium",
            "Which sizes the supports have: tip, stem and foot.",
        )
        .def,
        shape,
        ranged(
            "lean",
            "Lean",
            Unit::Radian,
            [5.0_f64.to_radians(), 60.0_f64.to_radians()],
            45.0_f64.to_radians(),
            "How far a leaning support leans from straight up.",
        )
        .def,
        ranged(
            "spacing",
            "Spacing",
            Unit::Millimetre,
            [0.5, 50.0],
            4.0,
            "How far apart supports touch the model. Closer holds better and leaves more marks.",
        )
        .def,
        yes_no(
            "join",
            "Join earlier supports",
            true,
            "Lets tree supports branch off thicker supports made by earlier rules.",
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
