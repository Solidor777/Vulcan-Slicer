// SPDX-License-Identifier: GPL-3.0-only
//! Tests for parameter definitions and schemas.

use super::*;

/// A parameter name known to be valid.
fn n(s: &str) -> ParamName {
    ParamName::new(s).unwrap()
}

/// A bool parameter named `name`.
fn flag(name: &str) -> ParamDef {
    ParamDef {
        name: n(name),
        label: name.into(),
        ty: ParamType::Bool,
        default: None,
        help: String::new(),
    }
}

/// A group with id `id` over the named parameters.
fn group(id: &str, params: &[&str]) -> ParamGroup {
    ParamGroup {
        id: QualifiedName::parse(id).unwrap(),
        label: id.into(),
        params: params.iter().map(|p| n(p)).collect(),
    }
}

/// A schema of the bool parameters `a` and `b`.
fn ab() -> ParamSchema {
    ParamSchema::new(vec![flag("a"), flag("b")]).unwrap()
}

/// Groups must cover every parameter exactly once, name only defined parameters, be non-empty
/// and have distinct ids.
#[test]
fn groups_must_cover_every_parameter_once() {
    let ok = ab().with_groups(vec![group("t.one", &["a", "b"])]).unwrap();
    assert_eq!(ok.group_of(&n("b")).unwrap().id.to_string(), "t.one");
    let reason = |groups: Vec<ParamGroup>| match ab().with_groups(groups) {
        Err(SchemaError::InvalidGroups { reason }) => reason,
        other => panic!("expected InvalidGroups, got {other:?}"),
    };
    assert_eq!(reason(vec![group("t.one", &["a"])]), "ungrouped_param");
    assert_eq!(
        reason(vec![group("t.one", &["a", "b"]), group("t.two", &["b"])]),
        "param_in_two_groups"
    );
    assert_eq!(
        reason(vec![group("t.one", &["a", "b", "c"])]),
        "unknown_param"
    );
    assert_eq!(
        reason(vec![group("t.one", &["a", "b"]), group("t.two", &[])]),
        "empty_group"
    );
    assert_eq!(
        reason(vec![group("t.one", &["a"]), group("t.one", &["b"])]),
        "duplicate_group"
    );
}

/// The options group holds every parameter in schema order; an empty schema gets none.
#[test]
fn grouped_as_options_puts_every_parameter_in_one_options_group() {
    let schema = ab().grouped_as_options();
    assert_eq!(schema.groups().len(), 1);
    let only = &schema.groups()[0];
    assert_eq!(only.id.to_string(), OPTIONS_GROUP);
    assert_eq!(only.label, "Options");
    assert_eq!(only.params, vec![n("a"), n("b")]);
    assert!(
        ParamSchema::empty()
            .grouped_as_options()
            .groups()
            .is_empty()
    );
}

/// A width in millimetres from 0 to 1000, default 10.
fn width() -> ParamDef {
    ParamDef {
        name: n("width"),
        label: "Width".into(),
        ty: ParamType::Number {
            unit: Unit::Millimetre,
            min: 0.0,
            max: 1000.0,
        },
        default: Some(Value::mm(10.0)),
        help: String::new(),
    }
}

/// A number is checked for its type, then its unit, then finiteness, then its range.
#[test]
fn number_check_enforces_type_unit_finiteness_and_range() {
    let w = width();
    assert_eq!(w.check(&Value::mm(12.5)), Ok(()));
    assert_eq!(w.check(&Value::mm(1000.0)), Ok(()));
    assert!(matches!(
        w.check(&Value::mm(1000.5)),
        Err(SchemaError::OutOfRange { .. })
    ));
    assert!(matches!(
        w.check(&Value::mm(f64::NAN)),
        Err(SchemaError::NotFinite { .. })
    ));
    assert!(matches!(
        w.check(&Value::mm(f64::INFINITY)),
        Err(SchemaError::NotFinite { .. })
    ));
    assert!(matches!(
        w.check(&Value::rad(1.0)),
        Err(SchemaError::UnitMismatch {
            expected: Unit::Millimetre,
            found: Unit::Radian,
            ..
        })
    ));
    assert!(matches!(
        w.check(&Value::Text("x".into())),
        Err(SchemaError::TypeMismatch {
            expected: "number",
            found: "text",
            ..
        })
    ));
    assert_eq!(w.unit(), Unit::Millimetre);
}

/// An integer is checked against its inclusive range.
#[test]
fn int_check_enforces_the_range() {
    let count = ParamDef {
        name: n("count"),
        label: "Count".into(),
        ty: ParamType::Int { min: 1, max: 4 },
        default: None,
        help: String::new(),
    };
    assert_eq!(count.check(&Value::Int(1)), Ok(()));
    assert_eq!(count.check(&Value::Int(4)), Ok(()));
    assert_eq!(
        count.check(&Value::Int(5)),
        Err(SchemaError::IntOutOfRange {
            name: n("count"),
            value: 5,
            min: 1,
            max: 4
        })
    );
    assert_eq!(count.unit(), Unit::Dimensionless);
}

/// A text limit of three accepts three characters of any byte length.
#[test]
fn text_limit_counts_characters_not_bytes() {
    let t = ParamDef {
        name: n("label"),
        label: "Label".into(),
        ty: ParamType::Text {
            multiline: false,
            max_chars: 3,
        },
        default: None,
        help: String::new(),
    };
    assert_eq!(t.check(&Value::Text("éé日".into())), Ok(()));
    assert!(matches!(
        t.check(&Value::Text("abcd".into())),
        Err(SchemaError::TextTooLong {
            max_chars: 3,
            found_chars: 4,
            ..
        })
    ));
}

/// A choice must name an option, an empty reference needs an optional parameter, and the
/// any-type accepts every value.
#[test]
fn choice_and_reference_rules() {
    let options = vec![
        ChoiceOption {
            id: "solid".into(),
            label: "Solid".into(),
        },
        ChoiceOption {
            id: "dashed".into(),
            label: "Dashed".into(),
        },
    ];
    let style = ParamDef {
        name: n("style"),
        label: "Style".into(),
        ty: ParamType::Choice { options },
        default: None,
        help: String::new(),
    };
    assert_eq!(style.check(&Value::Choice("dashed".into())), Ok(()));
    assert!(matches!(
        style.check(&Value::Choice("dotted".into())),
        Err(SchemaError::UnknownChoice { .. })
    ));
    let required = ParamDef {
        name: n("anchor"),
        label: "Anchor".into(),
        ty: ParamType::Ref {
            kinds: vec![],
            optional: false,
        },
        default: None,
        help: String::new(),
    };
    assert!(matches!(
        required.check(&Value::Ref(None)),
        Err(SchemaError::NullRef { .. })
    ));
    let optional = ParamDef {
        ty: ParamType::Ref {
            kinds: vec![],
            optional: true,
        },
        ..required
    };
    assert_eq!(optional.check(&Value::Ref(None)), Ok(()));
    let any = ParamDef {
        name: n("value"),
        label: "Value".into(),
        ty: ParamType::Any,
        default: None,
        help: String::new(),
    };
    assert_eq!(any.check(&Value::Bool(true)), Ok(()));
}

/// The point, path and mesh types check only the variant, and a point is in millimetres.
#[test]
fn point_path_and_mesh_check_only_the_variant() {
    let def = |ty| ParamDef {
        name: n("p"),
        label: "P".into(),
        ty,
        default: None,
        help: String::new(),
    };
    let point = def(ParamType::Point3);
    assert_eq!(
        point.check(&Value::Point3(glam::DVec3::new(1.0, 2.0, 3.0))),
        Ok(())
    );
    assert_eq!(point.unit(), Unit::Millimetre);
    assert!(matches!(
        point.check(&Value::Bool(true)),
        Err(SchemaError::TypeMismatch {
            expected: "point3",
            found: "bool",
            ..
        })
    ));
    let path = def(ParamType::FilePath {
        save: false,
        extensions: vec![],
    });
    assert_eq!(path.check(&Value::Path("a".into())), Ok(()));
    assert_eq!(
        def(ParamType::Mesh).check(&Value::Mesh(blake3::hash(&[1]))),
        Ok(())
    );
    assert_eq!(
        def(ParamType::RefList { kinds: vec![] }).check(&Value::RefList(vec![])),
        Ok(())
    );
    assert_eq!(def(ParamType::Bool).check(&Value::Bool(false)), Ok(()));
}

/// A point or an any-typed value with a NaN or infinite component is refused: the file format
/// cannot hold it, and NaN never compares equal, so undo could not match it.
#[test]
fn points_and_any_typed_values_must_be_finite() {
    let def = |ty| ParamDef {
        name: n("p"),
        label: "P".into(),
        ty,
        default: None,
        help: String::new(),
    };
    let not_finite = Err(SchemaError::NotFinite { name: n("p") });
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let point = Value::Point3(glam::DVec3::new(1.0, bad, 0.0));
        assert_eq!(def(ParamType::Point3).check(&point), not_finite);
        assert_eq!(def(ParamType::Any).check(&point), not_finite);
        assert_eq!(def(ParamType::Any).check(&Value::mm(bad)), not_finite);
    }
    assert_eq!(def(ParamType::Any).check(&Value::mm(1.0)), Ok(()));
}

/// Resolving returns every defined parameter, and names the first unknown or missing one.
#[test]
fn resolve_fills_defaults_and_rejects_unknown_and_missing() {
    let label = ParamDef {
        name: n("label"),
        label: "Label".into(),
        ty: ParamType::Text {
            multiline: false,
            max_chars: 50,
        },
        default: None,
        help: String::new(),
    };
    let schema = ParamSchema::new(vec![width(), label]).unwrap();
    let given = ParamValues::from([(n("label"), Value::Text("a".into()))]);
    let resolved = schema.resolve(&given).unwrap();
    assert_eq!(resolved.get(&n("width")), Some(&Value::mm(10.0)));
    assert_eq!(resolved.get(&n("label")), Some(&Value::Text("a".into())));
    assert_eq!(
        schema.resolve(&ParamValues::new()),
        Err(SchemaError::MissingParam { name: n("label") })
    );
    let extra = ParamValues::from([
        (n("label"), Value::Text("a".into())),
        (n("depth"), Value::mm(1.0)),
    ]);
    assert_eq!(
        schema.resolve(&extra),
        Err(SchemaError::UnknownParam { name: n("depth") })
    );
    let wrong = ParamValues::from([(n("label"), Value::Int(1))]);
    assert!(matches!(
        schema.resolve(&wrong),
        Err(SchemaError::TypeMismatch { .. })
    ));
}

/// A schema refuses each malformed definition with its own reason token.
#[test]
fn schema_rejects_bad_definitions() {
    assert_eq!(
        ParamSchema::new(vec![width(), width()]).err(),
        Some(SchemaError::DuplicateParam { name: n("width") })
    );
    let inverted = ParamDef {
        ty: ParamType::Number {
            unit: Unit::Millimetre,
            min: 5.0,
            max: 1.0,
        },
        ..width()
    };
    assert!(matches!(
        ParamSchema::new(vec![inverted]),
        Err(SchemaError::InvalidDefinition {
            reason: "inverted_range",
            ..
        })
    ));
    let bad_default = ParamDef {
        default: Some(Value::mm(-1.0)),
        ..width()
    };
    assert!(matches!(
        ParamSchema::new(vec![bad_default]),
        Err(SchemaError::InvalidDefinition {
            reason: "default_fails_check",
            ..
        })
    ));
    let no_options = ParamDef {
        name: n("style"),
        label: "Style".into(),
        ty: ParamType::Choice { options: vec![] },
        default: None,
        help: String::new(),
    };
    assert!(matches!(
        ParamSchema::new(vec![no_options]),
        Err(SchemaError::InvalidDefinition {
            reason: "empty_choice_list",
            ..
        })
    ));
}

/// The remaining definition faults each give their reason token.
#[test]
fn schema_names_every_definition_fault() {
    let reason_of = |ty| {
        let def = ParamDef {
            name: n("p"),
            label: "P".into(),
            ty,
            default: None,
            help: String::new(),
        };
        match ParamSchema::new(vec![def]) {
            Err(SchemaError::InvalidDefinition { reason, .. }) => Some(reason),
            _ => None,
        }
    };
    let option = |id: &str| ChoiceOption {
        id: id.into(),
        label: "Option".into(),
    };
    assert_eq!(
        reason_of(ParamType::Number {
            unit: Unit::Dimensionless,
            min: 0.0,
            max: f64::INFINITY
        }),
        Some("non_finite_bound")
    );
    assert_eq!(
        reason_of(ParamType::Number {
            unit: Unit::Dimensionless,
            min: f64::NAN,
            max: 1.0
        }),
        Some("non_finite_bound")
    );
    assert_eq!(
        reason_of(ParamType::Int { min: 2, max: 1 }),
        Some("inverted_range")
    );
    assert_eq!(
        reason_of(ParamType::Choice {
            options: vec![option("Solid")]
        }),
        Some("invalid_choice_id")
    );
    assert_eq!(
        reason_of(ParamType::Choice {
            options: vec![option("solid"), option("solid")]
        }),
        Some("duplicate_choice_id")
    );
    assert_eq!(
        reason_of(ParamType::Text {
            multiline: true,
            max_chars: 0
        }),
        Some("zero_text_limit")
    );
    assert_eq!(reason_of(ParamType::Bool), None);
}

/// A schema keeps its definitions in the order given and finds one by name.
#[test]
fn schema_lists_and_finds_definitions() {
    let schema = ParamSchema::new(vec![width()]).unwrap();
    assert_eq!(schema.defs().len(), 1);
    assert_eq!(schema.get(&n("width")), Some(&width()));
    assert_eq!(schema.get(&n("depth")), None);
    assert!(ParamSchema::empty().defs().is_empty());
    assert_eq!(ParamSchema::default(), ParamSchema::empty());
}

/// A list of points with three to ten items, named `vertices`.
fn vertices() -> ParamDef {
    ParamDef {
        name: n("vertices"),
        label: "Vertices".into(),
        ty: ParamType::List {
            item: Box::new(ParamType::Point3),
            min_len: 3,
            max_len: 10,
        },
        default: None,
        help: String::new(),
    }
}

/// Each item is checked under the parameter's name, and the length against its limits.
#[test]
fn list_params_check_each_item_and_the_length() {
    let def = vertices();
    let point = |x, y| Value::Point3(glam::DVec3::new(x, y, 0.0));
    let tri = Value::List(vec![point(0.0, 0.0), point(1.0, 0.0), point(0.0, 1.0)]);
    assert_eq!(def.check(&tri), Ok(()));
    assert_eq!(
        def.check(&Value::List(vec![point(0.0, 0.0)])),
        Err(SchemaError::ListLength {
            name: n("vertices"),
            min: 3,
            max: 10,
            found: 1
        })
    );
    let mixed = Value::List(vec![point(0.0, 0.0), Value::Bool(true), point(0.0, 1.0)]);
    assert!(matches!(
        def.check(&mixed),
        Err(SchemaError::TypeMismatch { .. })
    ));
    let nan = Value::List(vec![point(f64::NAN, 0.0); 3]);
    assert!(matches!(
        def.check(&nan),
        Err(SchemaError::NotFinite { .. })
    ));
    assert_eq!(Value::List(vec![]).type_name(), "list");
    assert!(matches!(
        def.check(&Value::Bool(true)),
        Err(SchemaError::TypeMismatch {
            expected: "list",
            ..
        })
    ));
}

/// An item type that is a list, a reference or text is refused when the schema is built.
#[test]
fn list_definitions_refuse_nested_or_reference_items() {
    let items = [
        ParamType::List {
            item: Box::new(ParamType::Bool),
            min_len: 0,
            max_len: 1,
        },
        ParamType::Ref {
            kinds: vec![],
            optional: true,
        },
        ParamType::Text {
            multiline: false,
            max_chars: 4,
        },
    ];
    for item in items {
        let def = ParamDef {
            name: n("l"),
            label: "L".into(),
            ty: ParamType::List {
                item: Box::new(item),
                min_len: 0,
                max_len: 4,
            },
            default: None,
            help: String::new(),
        };
        assert_eq!(
            ParamSchema::new(vec![def]).unwrap_err(),
            SchemaError::InvalidDefinition {
                name: n("l"),
                reason: "invalid_list_item"
            }
        );
    }
}

/// A list whose length limits are inverted is refused, and a list of lengths has the unit of its
/// items.
#[test]
fn list_definitions_check_the_length_range_and_take_the_item_unit() {
    let list = |min_len, max_len| ParamDef {
        name: n("l"),
        label: "L".into(),
        ty: ParamType::List {
            item: Box::new(ParamType::Number {
                unit: Unit::Millimetre,
                min: 0.0,
                max: 1.0,
            }),
            min_len,
            max_len,
        },
        default: None,
        help: String::new(),
    };
    assert_eq!(
        ParamSchema::new(vec![list(3, 2)]).unwrap_err(),
        SchemaError::InvalidDefinition {
            name: n("l"),
            reason: "inverted_range"
        }
    );
    assert_eq!(list(0, 2).unit(), Unit::Millimetre);
    assert_eq!(
        list(0, 2).check(&Value::List(vec![Value::mm(2.0)])),
        Err(SchemaError::OutOfRange {
            name: n("l"),
            value: 2.0,
            min: 0.0,
            max: 1.0
        })
    );
}

/// A height in millimetres from 0 to 1000, default 10.
fn height() -> ParamDef {
    ParamDef {
        name: n("height"),
        label: "Height".into(),
        ..width()
    }
}

/// A link joins two number parameters of one unit, changes no check, and is listed in order.
#[test]
fn ratio_link_joins_two_numbers_of_one_unit() {
    let schema = ParamSchema::new(vec![width(), height()]).unwrap();
    assert!(schema.ratio_links().is_empty());
    let linked = schema
        .clone()
        .with_ratio_link(n("width"), n("height"))
        .unwrap();
    assert_eq!(linked.ratio_links(), &[(n("width"), n("height"))]);
    let given = ParamValues::from([(n("width"), Value::mm(40.0))]);
    assert_eq!(linked.resolve(&given), schema.resolve(&given));
}

/// An unknown name, a non-number, mixed units and a name linked to itself are refused.
#[test]
fn ratio_link_refuses_unsuitable_pairs() {
    let flag = ParamDef {
        name: n("flag"),
        label: "Flag".into(),
        ty: ParamType::Bool,
        default: None,
        help: String::new(),
    };
    let turn = ParamDef {
        name: n("turn"),
        label: "Turn".into(),
        ty: ParamType::Number {
            unit: Unit::Radian,
            min: 0.0,
            max: 7.0,
        },
        default: None,
        help: String::new(),
    };
    let schema = ParamSchema::new(vec![width(), height(), flag, turn]).unwrap();
    let invalid = |name: &str| {
        Err(SchemaError::InvalidDefinition {
            name: n(name),
            reason: "invalid_ratio_link",
        })
    };
    assert_eq!(
        schema.clone().with_ratio_link(n("width"), n("missing")),
        invalid("missing")
    );
    assert_eq!(
        schema.clone().with_ratio_link(n("width"), n("flag")),
        invalid("flag")
    );
    assert_eq!(
        schema.clone().with_ratio_link(n("width"), n("turn")),
        invalid("width")
    );
    assert_eq!(
        schema.with_ratio_link(n("width"), n("width")),
        invalid("width")
    );
}

/// An applicability rule is stored, read back, and changes no check.
#[test]
fn applies_to_is_stored_and_read_back() {
    let to = ParamDef {
        name: n("to"),
        label: "To".into(),
        ty: ParamType::Ref {
            kinds: Vec::new(),
            optional: true,
        },
        default: None,
        help: String::new(),
    };
    let schema = ParamSchema::new(vec![width(), to]).unwrap();
    assert!(schema.applies_to(&n("width")).is_none());
    let kind = KindId::parse("scene.sphere").unwrap();
    let ruled = schema
        .clone()
        .with_applies_to(n("width"), n("to"), vec![kind.clone()])
        .unwrap();
    assert_eq!(ruled.applies_to(&n("width")), Some((&n("to"), &[kind][..])));
    assert!(ruled.applies_to(&n("to")).is_none());
    let given = ParamValues::from([(n("width"), Value::mm(40.0))]);
    assert_eq!(ruled.resolve(&given), schema.resolve(&given));
}

/// An unknown parameter, an unknown or non-reference target of the rule and a parameter ruled by
/// itself are refused.
#[test]
fn applies_to_refuses_unsuitable_rules() {
    let to = ParamDef {
        name: n("to"),
        label: "To".into(),
        ty: ParamType::Ref {
            kinds: Vec::new(),
            optional: true,
        },
        default: None,
        help: String::new(),
    };
    let schema = ParamSchema::new(vec![width(), height(), to]).unwrap();
    let invalid = |name: &str| {
        Err(SchemaError::InvalidDefinition {
            name: n(name),
            reason: "invalid_applies_to",
        })
    };
    assert_eq!(
        schema
            .clone()
            .with_applies_to(n("missing"), n("to"), vec![]),
        invalid("missing")
    );
    assert_eq!(
        schema
            .clone()
            .with_applies_to(n("width"), n("missing"), vec![]),
        invalid("missing")
    );
    assert_eq!(
        schema
            .clone()
            .with_applies_to(n("width"), n("height"), vec![]),
        invalid("height")
    );
    assert_eq!(
        schema.with_applies_to(n("to"), n("to"), vec![]),
        invalid("to")
    );
}

/// A 3D point and a rotation each accept only their own variant and refuse a non-finite
/// component, also under the any-type; their units are millimetres and radians.
#[test]
fn point3_and_rotation_check_their_type_and_finiteness() {
    use glam::DVec3;
    let def = |ty| ParamDef {
        name: n("at"),
        label: "At".into(),
        ty,
        default: None,
        help: String::new(),
    };
    assert_eq!(
        def(ParamType::Point3).check(&Value::Point3(DVec3::ONE)),
        Ok(())
    );
    assert_eq!(
        def(ParamType::Rotation).check(&Value::Rotation(DVec3::ONE)),
        Ok(())
    );
    assert!(matches!(
        def(ParamType::Point3).check(&Value::Rotation(DVec3::ONE)),
        Err(SchemaError::TypeMismatch { .. })
    ));
    assert!(matches!(
        def(ParamType::Rotation).check(&Value::Point3(DVec3::ONE)),
        Err(SchemaError::TypeMismatch { .. })
    ));
    assert!(matches!(
        def(ParamType::Rotation).check(&Value::Rotation(DVec3::new(f64::NAN, 0.0, 0.0))),
        Err(SchemaError::NotFinite { .. })
    ));
    assert!(matches!(
        def(ParamType::Point3).check(&Value::Point3(DVec3::new(0.0, 0.0, f64::NEG_INFINITY))),
        Err(SchemaError::NotFinite { .. })
    ));
    assert!(matches!(
        def(ParamType::Any).check(&Value::Point3(DVec3::new(0.0, f64::INFINITY, 0.0))),
        Err(SchemaError::NotFinite { .. })
    ));
    assert!(matches!(
        def(ParamType::Any).check(&Value::Rotation(DVec3::new(0.0, f64::NAN, 0.0))),
        Err(SchemaError::NotFinite { .. })
    ));
    assert_eq!(def(ParamType::Point3).unit(), Unit::Millimetre);
    assert_eq!(def(ParamType::Rotation).unit(), Unit::Radian);
}

/// A list takes 3D point and rotation items, and checks each.
#[test]
fn a_list_may_hold_point3_and_rotation_items() {
    use glam::DVec3;
    for (item, value) in [
        (ParamType::Point3, Value::Point3(DVec3::new(1.0, 2.0, 3.0))),
        (
            ParamType::Rotation,
            Value::Rotation(DVec3::new(0.1, 0.2, 0.3)),
        ),
    ] {
        let def = ParamDef {
            name: n("items"),
            label: "Items".into(),
            ty: ParamType::List {
                item: Box::new(item),
                min_len: 0,
                max_len: 4,
            },
            default: None,
            help: String::new(),
        };
        assert!(ParamSchema::new(vec![def.clone()]).is_ok());
        assert_eq!(def.check(&Value::List(vec![value.clone(), value])), Ok(()));
    }
}
