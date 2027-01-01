// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the schema field editors and their helpers.

use egui_kittest::kittest::{NodeT, Queryable};
use std::f64::consts::FRAC_PI_2;

use glam::DVec3;
use vulcan_graph::{GestureId, ParamDef, ParamName, ParamType, Unit, Value};

use super::{
    EditorEnv, FieldValue, ParamChange, ParamEdit, list_text, number_text, param_field,
    track_gesture,
};
use crate::fixtures::strings;
use crate::{Strings, Text};

#[test]
fn field_values_report_agreement_and_mixture() {
    let (a, b) = (Value::mm(1.0), Value::mm(2.0));
    assert_eq!(FieldValue::from_values(&[]), FieldValue::Missing);
    assert_eq!(
        FieldValue::from_values(&[&a, &a]),
        FieldValue::Single(a.clone())
    );
    assert_eq!(
        FieldValue::from_values(&[&a, &b]),
        FieldValue::Mixed(a.clone())
    );
}

#[test]
fn number_text_uses_display_units_and_a_dash_for_mixed() {
    let strings = strings();
    assert_eq!(
        number_text(Some(123.4), Unit::Millimetre, &strings),
        "123.40 mm"
    );
    // A value that rounds to nothing has no sign.
    assert_eq!(
        number_text(Some(-1e-9), Unit::Millimetre, &strings),
        "0.00 mm"
    );
    assert_eq!(number_text(None, Unit::Millimetre, &strings), "—");
}

/// The state of a one-field harness: what the field shows and what it reported.
struct FieldState {
    /// The English strings.
    strings: Strings,
    /// The definition of the field.
    def: ParamDef,
    /// The value the field shows.
    value: FieldValue,
    /// Every change the field reported, in order.
    changes: Vec<ParamChange>,
    /// Whether a reported change replaces the shown value, as a caller that applies it does.
    follow: bool,
}

/// A harness that draws `def` with `value` through `param_field`.
fn field_harness(def: ParamDef, value: FieldValue) -> egui_kittest::Harness<'static, FieldState> {
    harness_following(def, value, false)
}

/// Like `field_harness`; with `follow` set, a reported whole-value change becomes the shown value.
fn harness_following(
    def: ParamDef,
    value: FieldValue,
    follow: bool,
) -> egui_kittest::Harness<'static, FieldState> {
    let state = FieldState {
        follow,
        strings: strings(),
        def,
        value,
        changes: Vec::new(),
    };
    egui_kittest::Harness::new_ui_state(
        |ui, state| {
            let env = EditorEnv {
                strings: &state.strings,
                enabled: true,
            };
            if let Some(change) = param_field(ui, &state.def, &state.value, &env) {
                if let (true, ParamEdit::Set(value)) = (state.follow, &change.edit) {
                    state.value = FieldValue::Single(value.clone());
                }
                state.changes.push(change);
            }
        },
        state,
    )
}

#[test]
fn dragging_a_mixed_number_starts_from_the_first_objects_value() {
    let def = ParamDef {
        name: ParamName::new("width").unwrap(),
        help: String::new(),
        label: "Width".into(),
        ty: ParamType::Number {
            unit: Unit::Millimetre,
            min: 0.0,
            max: 1000.0,
        },
        default: Some(Value::mm(1.0)),
    };
    let mut harness = field_harness(def, FieldValue::Mixed(Value::mm(40.0)));
    harness.run();
    let start = harness.get_by_label("Width").rect().center();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    harness.hover_at(start);
    harness.step();
    harness.event(button(start, true));
    harness.step();
    let mut at = start;
    for _ in 0..4 {
        at.x += 5.0;
        harness.hover_at(at);
        harness.step();
    }
    harness.event(button(at, false));
    harness.run();
    let changes = &harness.state().changes;
    assert!(!changes.is_empty(), "the drag must report a change");
    for change in changes {
        let ParamEdit::Set(Value::Number { value, .. }) = &change.edit else {
            panic!("a number field sets a number");
        };
        assert!(
            (*value - 40.0).abs() < 10.0 && *value > 40.0,
            "the drag must start near 40 mm, got {value}"
        );
    }
}

#[test]
fn a_typed_change_carries_no_gesture_even_when_one_was_left_behind() {
    let ctx = egui::Context::default();
    let output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let response = ui.allocate_response(egui::vec2(10.0, 10.0), egui::Sense::drag());
        ui.data_mut(|data| data.insert_temp(response.id, GestureId::fresh()));
        assert_eq!(track_gesture(ui, &response), None);
        assert_eq!(
            ui.data(|data| data.get_temp::<GestureId>(response.id)),
            None
        );
    });
    output.drop_without_applying_deltas();
}

#[test]
fn a_read_only_row_keeps_its_value_text_and_has_the_parameter_name() {
    let def = ParamDef {
        name: ParamName::new("data").unwrap(),
        help: String::new(),
        label: "Data".into(),
        ty: ParamType::Mesh,
        default: None,
    };
    let value = FieldValue::Single(Value::Mesh([0; 32].into()));
    let mut harness = field_harness(def, value);
    harness.run();
    let node = harness
        .query_all_by_value("Mesh")
        .find(|node| node.accesskit_node().role() == egui::accesskit::Role::Label)
        .expect("the label node keeps the value text");
    assert_eq!(node.accesskit_node().label().as_deref(), Some("Data"));
}

/// A list parameter named `vertices` whose items have the type `item`.
fn list_def(item: ParamType) -> ParamDef {
    ParamDef {
        name: ParamName::new("vertices").unwrap(),
        help: String::new(),
        label: "Vertices".into(),
        ty: ParamType::List {
            item: Box::new(item),
            min_len: 0,
            max_len: 8,
        },
        default: None,
    }
}

/// Draws `def` showing `value`, types `text` into it, presses Enter and returns the last change
/// the field reported.
fn type_into_field(def: &ParamDef, value: &FieldValue, text: &str) -> Option<ParamChange> {
    let mut harness = field_harness(def.clone(), value.clone());
    harness.run();
    harness.get_by_label(&def.label).click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    if text.is_empty() {
        harness.key_press(egui::Key::Backspace);
    } else {
        harness.event(egui::Event::Text(text.to_owned()));
    }
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.state().changes.last().cloned()
}

/// A list of 3D points shows and reads three numbers per item in the display length unit.
#[test]
fn a_list_field_reads_and_writes_point3_items_in_display_units() {
    let def = list_def(ParamType::Point3);
    let items = [Value::Point3(DVec3::new(10.0, 20.0, 30.0))];
    assert_eq!(list_text(&items), "10 20 30");
    let change = type_into_field(
        &def,
        &FieldValue::Single(Value::List(vec![])),
        "1 2 3; 4 5 6",
    );
    assert_eq!(
        change.map(|c| c.edit),
        Some(ParamEdit::Set(Value::List(vec![
            Value::Point3(DVec3::new(1.0, 2.0, 3.0)),
            Value::Point3(DVec3::new(4.0, 5.0, 6.0)),
        ])))
    );
}

/// A list of rotations shows and reads three numbers per item in the display angle unit.
#[test]
fn a_list_field_reads_and_writes_rotation_items_in_display_units() {
    let def = list_def(ParamType::Rotation);
    let items = [Value::Rotation(DVec3::new(FRAC_PI_2, 0.0, 0.0))];
    assert_eq!(list_text(&items), "90 0 0");
    let change = type_into_field(&def, &FieldValue::Single(Value::List(vec![])), "90 0 180");
    assert_eq!(
        change.map(|c| c.edit),
        Some(ParamEdit::Set(Value::List(vec![Value::Rotation(
            DVec3::new(FRAC_PI_2, 0.0, std::f64::consts::PI)
        )])))
    );
}

/// Text that does not parse as the item type, or has an empty item, writes nothing.
#[test]
fn a_malformed_list_writes_nothing() {
    let def = list_def(ParamType::Point3);
    for text in ["1 2 3; 4", "1 2 3;; 4 5 6", "a b c", "1 2"] {
        let change = type_into_field(&def, &FieldValue::Single(Value::List(vec![])), text);
        assert_eq!(change, None, "{text}");
    }
}

/// A list that parses but fails the parameter's own check writes nothing.
#[test]
fn a_list_beyond_the_length_limit_writes_nothing() {
    let def = list_def(ParamType::Bool);
    let nine = ["true"; 9].join("; ");
    let shown = FieldValue::Single(Value::List(vec![]));
    let change = type_into_field(&def, &shown, &nine);
    assert_eq!(change, None);
}

/// Booleans, numbers and choices are typed as their own text, and an empty text is an empty list.
#[test]
fn a_list_field_reads_other_item_types_and_an_empty_text() {
    let shown = FieldValue::Single(Value::List(vec![Value::Bool(true)]));
    let bools = type_into_field(&list_def(ParamType::Bool), &shown, "false; true");
    assert_eq!(
        bools.map(|c| c.edit),
        Some(ParamEdit::Set(Value::List(vec![
            Value::Bool(false),
            Value::Bool(true)
        ])))
    );
    let empty = type_into_field(&list_def(ParamType::Bool), &shown, "");
    assert_eq!(
        empty.map(|c| c.edit),
        Some(ParamEdit::Set(Value::List(vec![])))
    );
    let lengths = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.0,
        max: 1000.0,
    };
    let typed = type_into_field(&list_def(lengths), &shown, "12.5; 3");
    assert_eq!(
        typed.map(|c| c.edit),
        Some(ParamEdit::Set(Value::List(vec![
            Value::mm(12.5),
            Value::mm(3.0)
        ])))
    );
}

/// A list shows as its items in the display unit, and an untouched field reports no change.
#[test]
fn an_untouched_list_field_shows_its_text_and_reports_nothing() {
    let def = list_def(ParamType::Point3);
    let value = Value::List(vec![
        Value::Point3(DVec3::new(1.5, 2.0, 0.0)),
        Value::Point3(DVec3::new(3.0, 4.0, 5.0)),
    ]);
    let mut harness = field_harness(def, FieldValue::Single(value));
    harness.run();
    assert!(
        harness
            .query_all_by_value("1.5 2 0; 3 4 5")
            .next()
            .is_some()
    );
    assert!(harness.state().changes.is_empty());
}

/// A list field over objects whose lists differ is read-only: it shows the mixed marker, offers no
/// text input, and reports no change.
#[test]
fn a_list_field_over_differing_lists_is_read_only() {
    let first = Value::List(vec![Value::Bool(true)]);
    let mixed_text = strings().text(Text::FieldMixed).to_owned();
    let mut harness = field_harness(list_def(ParamType::Bool), FieldValue::Mixed(first));
    harness.run();
    assert!(harness.query_all_by_value(&mixed_text).next().is_some());
    assert!(
        harness
            .query_all(egui_kittest::kittest::by().role(egui::accesskit::Role::TextInput))
            .next()
            .is_none()
    );
    assert!(harness.state().changes.is_empty());
}

/// A list field with no value yet is an editable empty list: typing items reports the list.
#[test]
fn a_list_field_with_no_value_yet_is_editable() {
    let def = list_def(ParamType::Point3);
    let change = type_into_field(&def, &FieldValue::Missing, "1 2 3; 4 5 6");
    assert_eq!(
        change.map(|c| c.edit),
        Some(ParamEdit::Set(Value::List(vec![
            Value::Point3(DVec3::new(1.0, 2.0, 3.0)),
            Value::Point3(DVec3::new(4.0, 5.0, 6.0)),
        ])))
    );
}

/// A length parameter of 0 to 1000 mm, labelled "Width".
fn width_def() -> ParamDef {
    ParamDef {
        name: ParamName::new("width").unwrap(),
        help: String::new(),
        label: "Width".into(),
        ty: ParamType::Number {
            unit: Unit::Millimetre,
            min: 0.0,
            max: 1000.0,
        },
        default: Some(Value::mm(1.0)),
    }
}

/// Focuses the field labelled `label`, replaces its text with `text` and presses Enter.
fn enter_text(harness: &mut egui_kittest::Harness<'static, FieldState>, label: &str, text: &str) {
    harness.get_by_label(label).click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.event(egui::Event::Text(text.to_owned()));
    harness.key_press(egui::Key::Enter);
    harness.run();
}

/// The role and the value text of the field labelled `label`.
fn role_and_text(
    harness: &egui_kittest::Harness<'static, FieldState>,
    label: &str,
) -> (egui::accesskit::Role, String) {
    let node = harness.get_by_label(label);
    (
        node.accesskit_node().role(),
        node.accesskit_node().value().unwrap_or_default(),
    )
}

/// The colour that the painted text `text` has, if some text shape shows exactly it.
fn painted_colour(
    harness: &egui_kittest::Harness<'static, FieldState>,
    text: &str,
) -> Option<egui::Color32> {
    harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(shape) if shape.galley.text() == text => shape
                .galley
                .job
                .sections
                .first()
                .map(|section| section.format.color),
            _ => None,
        })
}

#[test]
fn typed_arithmetic_writes_the_result_read_in_the_display_unit() {
    let angle = ParamDef {
        name: ParamName::new("angle").unwrap(),
        help: String::new(),
        label: "Angle".into(),
        ty: ParamType::Number {
            unit: Unit::Radian,
            min: 0.0,
            max: 7.0,
        },
        default: Some(Value::Number {
            value: 0.0,
            unit: Unit::Radian,
        }),
    };
    let start = FieldValue::Single(Value::mm(5.0));
    let change = type_into_field(&width_def(), &start, "35+35");
    assert_eq!(
        change.map(|c| c.edit),
        Some(ParamEdit::Set(Value::mm(70.0)))
    );
    let change = type_into_field(
        &angle,
        &FieldValue::Single(Value::Number {
            value: 0.5,
            unit: Unit::Radian,
        }),
        "45*2",
    );
    let Some(ParamChange {
        edit: ParamEdit::Set(Value::Number { value, .. }),
        ..
    }) = change
    else {
        panic!("45*2 must write a number");
    };
    assert!((value - FRAC_PI_2).abs() < 1e-12, "{value}");
}

#[test]
fn a_typed_result_is_shown_formatted_like_any_value() {
    let mut harness = harness_following(width_def(), FieldValue::Single(Value::mm(5.0)), true);
    harness.run();
    enter_text(&mut harness, "Width", "35+35");
    let (role, text) = role_and_text(&harness, "Width");
    assert_eq!(role, egui::accesskit::Role::SpinButton);
    assert!(text.starts_with("70") && !text.contains('+'), "{text}");
}

#[test]
fn invalid_arithmetic_stays_in_the_error_colour_and_writes_nothing() {
    let mut harness = harness_following(width_def(), FieldValue::Single(Value::mm(5.0)), true);
    harness.run();
    enter_text(&mut harness, "Width", "12+");
    assert!(harness.state().changes.is_empty());
    assert_eq!(
        role_and_text(&harness, "Width"),
        (egui::accesskit::Role::TextInput, "12+".to_owned())
    );
    assert_eq!(
        painted_colour(&harness, "12+"),
        Some(harness.ctx.global_style().visuals.error_fg_color)
    );
    enter_text(&mut harness, "Width", "12+3");
    let changes = &harness.state().changes;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].edit, ParamEdit::Set(Value::mm(15.0)));
    let (role, text) = role_and_text(&harness, "Width");
    assert_eq!(role, egui::accesskit::Role::SpinButton);
    assert!(text.starts_with("15"), "{text}");
}

#[test]
fn zero_in_a_field_that_must_be_positive_is_refused() {
    let factor = ParamDef {
        name: ParamName::new("factor").unwrap(),
        help: String::new(),
        label: "Factor".into(),
        ty: ParamType::Number {
            unit: Unit::Dimensionless,
            min: 0.0001,
            max: 10000.0,
        },
        default: None,
    };
    let one = FieldValue::Single(Value::Number {
        value: 1.0,
        unit: Unit::Dimensionless,
    });
    for text in ["0", "-2"] {
        let change = type_into_field(&factor, &one, text);
        assert!(change.is_none(), "{text}: {change:?}");
    }
}

#[test]
fn escape_drops_refused_text() {
    let mut harness = harness_following(width_def(), FieldValue::Single(Value::mm(5.0)), true);
    harness.run();
    enter_text(&mut harness, "Width", "12+");
    harness.get_by_label("Width").click();
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    let (role, text) = role_and_text(&harness, "Width");
    assert_eq!(role, egui::accesskit::Role::SpinButton);
    assert!(text.starts_with('5'), "{text}");
    assert!(harness.state().changes.is_empty());
}

#[test]
fn leaving_a_mixed_field_untouched_keeps_the_dash() {
    let mut harness = harness_following(width_def(), FieldValue::Mixed(Value::mm(5.0)), true);
    harness.run();
    harness.get_by_label("Width").click();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let (role, text) = role_and_text(&harness, "Width");
    assert_eq!(role, egui::accesskit::Role::SpinButton);
    assert_eq!(text, "—");
    assert!(harness.state().changes.is_empty());
}

#[test]
fn an_int_field_refuses_a_result_that_is_not_whole() {
    let def = ParamDef {
        name: ParamName::new("count").unwrap(),
        help: String::new(),
        label: "Count".into(),
        ty: ParamType::Int { min: 0, max: 100 },
        default: Some(Value::Int(1)),
    };
    let start = FieldValue::Single(Value::Int(5));
    let mut harness = field_harness(def.clone(), start.clone());
    harness.run();
    enter_text(&mut harness, "Count", "7/2");
    assert!(harness.state().changes.is_empty());
    assert_eq!(
        role_and_text(&harness, "Count"),
        (egui::accesskit::Role::TextInput, "7/2".to_owned())
    );
    let change = type_into_field(&def, &start, "6/3");
    assert_eq!(change.map(|c| c.edit), Some(ParamEdit::Set(Value::Int(2))));
}

/// A 3D point parameter named `position`.
fn position_def() -> ParamDef {
    ParamDef {
        name: ParamName::new("position").unwrap(),
        help: String::new(),
        label: "Position".into(),
        ty: ParamType::Point3,
        default: Some(Value::Point3(DVec3::ZERO)),
    }
}

/// A rotation parameter named `rotation`.
fn rotation_def() -> ParamDef {
    ParamDef {
        name: ParamName::new("rotation").unwrap(),
        help: String::new(),
        label: "Rotation".into(),
        ty: ParamType::Rotation,
        default: Some(Value::Rotation(DVec3::ZERO)),
    }
}

#[test]
fn differing_3d_points_keep_their_shared_components() {
    let a = Value::Point3(DVec3::new(1.0, 2.0, 3.0));
    let b = Value::Point3(DVec3::new(1.0, 5.0, 3.0));
    assert_eq!(
        FieldValue::from_values(&[&a, &b]),
        FieldValue::MixedTriple {
            values: [Some(1.0), None, Some(3.0)],
            first: DVec3::new(1.0, 2.0, 3.0)
        }
    );
    assert_eq!(
        FieldValue::from_values(&[&a, &a]),
        FieldValue::Single(a.clone())
    );
    let (r, s) = (
        Value::Rotation(DVec3::new(0.0, 1.0, 2.0)),
        Value::Rotation(DVec3::new(0.5, 1.0, 2.0)),
    );
    assert_eq!(
        FieldValue::from_values(&[&r, &s]),
        FieldValue::MixedTriple {
            values: [None, Some(1.0), Some(2.0)],
            first: DVec3::new(0.0, 1.0, 2.0)
        }
    );
}

#[test]
fn a_typed_z_coordinate_reports_point_z() {
    let start = FieldValue::Single(Value::Point3(DVec3::new(1.0, 2.0, 3.0)));
    let mut harness = field_harness(position_def(), start);
    harness.run();
    enter_text(&mut harness, "Position Z", "30");
    assert_eq!(
        harness.state().changes.last().map(|c| c.edit.clone()),
        Some(ParamEdit::PointZ(30.0))
    );
    enter_text(&mut harness, "Position X", "10+5");
    assert_eq!(
        harness.state().changes.last().map(|c| c.edit.clone()),
        Some(ParamEdit::PointX(15.0))
    );
    enter_text(&mut harness, "Position Y", "7");
    assert_eq!(
        harness.state().changes.last().map(|c| c.edit.clone()),
        Some(ParamEdit::PointY(7.0))
    );
}

#[test]
fn a_rotation_angle_is_typed_in_degrees_and_reported_in_radians() {
    let start = FieldValue::Single(Value::Rotation(DVec3::ZERO));
    let mut harness = field_harness(rotation_def(), start);
    harness.run();
    enter_text(&mut harness, "Rotation Y", "90");
    let edit = harness.state().changes.last().map(|c| c.edit.clone());
    assert!(
        matches!(edit, Some(ParamEdit::AngleY(y)) if (y - FRAC_PI_2).abs() < 1e-12),
        "{edit:?}"
    );
    enter_text(&mut harness, "Rotation X", "45");
    let edit = harness.state().changes.last().map(|c| c.edit.clone());
    assert!(
        matches!(edit, Some(ParamEdit::AngleX(x)) if (x - FRAC_PI_2 / 2.0).abs() < 1e-12),
        "{edit:?}"
    );
    enter_text(&mut harness, "Rotation Z", "180");
    let edit = harness.state().changes.last().map(|c| c.edit.clone());
    assert!(
        matches!(edit, Some(ParamEdit::AngleZ(z)) if (z - std::f64::consts::PI).abs() < 1e-12),
        "{edit:?}"
    );
}

#[test]
fn a_mixed_3d_point_shows_a_dash_only_where_the_objects_differ() {
    let start = FieldValue::MixedTriple {
        values: [Some(1.0), None, Some(3.0)],
        first: DVec3::new(1.0, 2.0, 3.0),
    };
    let mut harness = field_harness(position_def(), start);
    harness.run();
    let (_, y) = role_and_text(&harness, "Position Y");
    assert_eq!(y, "—");
    let (_, x) = role_and_text(&harness, "Position X");
    assert!(x.starts_with('1'), "{x}");
}

#[test]
fn a_text_survives_a_switch_to_another_program() {
    let def = ParamDef {
        name: ParamName::new("name").unwrap(),
        help: String::new(),
        label: "Name".into(),
        ty: ParamType::Text {
            multiline: false,
            max_chars: 40,
        },
        default: None,
    };
    let mut harness = field_harness(def, FieldValue::Single(Value::Text(String::new())));
    harness.run();
    harness.get_by_label("Name").focus();
    harness.run();
    harness.event(egui::Event::Text("Pa".to_owned()));
    harness.run();
    harness.input_mut().focused = false;
    harness.run();
    harness.input_mut().focused = true;
    harness.event(egui::Event::Text("ir".to_owned()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let changes: Vec<_> = harness
        .state()
        .changes
        .iter()
        .map(|change| &change.edit)
        .collect();
    assert_eq!(changes, [&ParamEdit::Set(Value::Text("Pair".to_owned()))]);
}

/// A box that the program gave the keyboard focus has its text unselected, so a click into it
/// must choose the text for typing to replace it.
#[test]
fn typing_into_a_clicked_box_replaces_its_number() {
    let value = FieldValue::Single(Value::mm(0.0));
    let mut harness = harness_following(width_def(), value, true);
    harness.run();
    harness.get_by_label("Width").focus();
    harness.run();
    harness.get_by_label("Width").click();
    harness.run();
    harness.event(egui::Event::Text("8".to_owned()));
    harness.key_press(egui::Key::Enter);
    harness.run();
    let value = harness.state().value.clone();
    assert_eq!(value, FieldValue::Single(Value::mm(8.0)));
}

#[test]
fn a_box_with_three_decimals_left_as_it_is_writes_nothing() {
    let value = FieldValue::Single(Value::mm(0.025));
    let mut harness = harness_following(width_def(), value, true);
    harness.run();
    assert_eq!(role_and_text(&harness, "Width").1, "0.025 mm");
    harness.get_by_label("Width").click();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.state().changes.is_empty());
}

#[test]
fn an_emptied_box_keeps_its_value() {
    let value = FieldValue::Single(Value::mm(5.0));
    let mut harness = harness_following(width_def(), value, true);
    harness.run();
    harness.get_by_label("Width").click();
    harness.run();
    harness.key_press(egui::Key::Delete);
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.state().changes.is_empty());
    // The box is a number box again, not a text field that shows what was refused.
    let (role, text) = role_and_text(&harness, "Width");
    assert_eq!(role, egui::accesskit::Role::SpinButton);
    assert_eq!(text, "5.00 mm");
}
