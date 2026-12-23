// SPDX-License-Identifier: AGPL-3.0-only
use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use glam::{DAffine3, DMat3, DVec3};
use vulcan_geom::Mesh;
use vulcan_graph::frames::Frames;
use vulcan_graph::scene::{self, GROUP, IMPORT, MODEL, PLACE};
use vulcan_graph::step::{PlacementStep, StepTypes};
use vulcan_graph::{
    Catalog, EditError, Editor, History, KindId, Message, ObjectId, ParamName, ParamValues,
    Transaction, Value,
};

use super::Place;

const EPS: f64 = 1e-9;

fn values(list: &[(&str, Value)]) -> ParamValues {
    list.iter()
        .map(|(id, value)| (ParamName::new(id).unwrap(), value.clone()))
        .collect()
}

fn turned(x: f64, y: f64, z: f64) -> DAffine3 {
    let settings = values(&[("turn", Value::Rotation(DVec3::new(x, y, z)))]);
    Place::new().matrix(&settings, DAffine3::IDENTITY)
}

#[test]
fn two_turns_in_the_other_order_give_another_matrix() {
    let x_then_z = turned(FRAC_PI_2, 0.0, FRAC_PI_2);
    let z_then_x = turned(FRAC_PI_2, 0.0, 0.0) * turned(0.0, 0.0, FRAC_PI_2);
    // z_then_x applies the turn about Z first: the rightmost matrix acts first.
    let z_then_x_expected = DMat3::from_cols(DVec3::Z, DVec3::NEG_X, DVec3::NEG_Y);
    let x_then_z_expected = DMat3::from_cols(DVec3::Y, DVec3::Z, DVec3::X);
    assert!(x_then_z.matrix3.abs_diff_eq(x_then_z_expected, EPS));
    assert!(z_then_x.matrix3.abs_diff_eq(z_then_x_expected, EPS));
}

#[test]
fn a_scale_after_a_turn_does_not_skew() {
    let frame = DAffine3::from_rotation_z(0.5);
    let pivot = DVec3::new(3.0, 4.0, 5.0);
    let settings = values(&[
        ("scale_x", Value::number(2.0)),
        ("pivot", Value::Point3(pivot)),
    ]);
    let after = Place::new().matrix(&settings, frame) * frame;
    let expected = frame.matrix3 * DMat3::from_diagonal(DVec3::new(2.0, 1.0, 1.0));
    assert!(after.matrix3.abs_diff_eq(expected, EPS));
    let still = frame.transform_point3(pivot);
    assert!(after.transform_point3(pivot).abs_diff_eq(still, EPS));
}

fn kind(id: &str) -> KindId {
    KindId::parse(id).unwrap()
}

/// A model made of one Place step with the factor `scale`, offset 10 mm along X.
fn model(
    edit: &mut Transaction<'_>,
    plate: ObjectId,
    parent: Option<ObjectId>,
    scale: f64,
) -> Result<ObjectId, EditError> {
    let factors = ["scale_x", "scale_y", "scale_z"].map(|id| (id, Value::number(scale)));
    let step = edit.insert(&kind(PLACE), values(&factors))?;
    let offset = DAffine3::from_translation(DVec3::new(10.0, 0.0, 0.0));
    let offset = offset.to_cols_array().map(Value::number).to_vec();
    edit.insert(
        &kind(MODEL),
        values(&[
            ("plate", Value::Ref(Some(plate))),
            ("parent", Value::Ref(parent)),
            ("offset", Value::List(offset)),
            ("last", Value::Ref(Some(step))),
        ]),
    )
}

#[test]
fn a_model_in_a_scaled_group_follows_it_and_a_model_on_a_scaled_model_does_not_resize() {
    let mut types = StepTypes::new();
    crate::register(&mut types);
    let mut catalog = Catalog::new();
    scene::add_scene_kinds(&mut catalog).unwrap();
    types.add_kinds(&mut catalog).unwrap();
    let document = scene::new_document(&catalog);
    let plate = document.objects().next().unwrap().id();
    let mut editor = Editor::from_parts(document, History::default(), Arc::new(catalog));
    let label = Message::parse("test.edit").unwrap();
    let (in_group, on_model) = editor
        .edit(&label, None, |edit| {
            let group = edit.insert(
                &kind(GROUP),
                values(&[
                    ("plate", Value::Ref(Some(plate))),
                    ("scale", Value::number(2.0)),
                ]),
            )?;
            let in_group = model(edit, plate, Some(group), 1.0)?;
            let scaled = model(edit, plate, None, 3.0)?;
            let on_model = model(edit, plate, Some(scaled), 1.0)?;
            Ok::<_, EditError>((in_group, on_model))
        })
        .unwrap();

    let frames = Frames::of(editor.document(), &types);
    let followed = frames.end(in_group);
    assert!(followed.matrix3.abs_diff_eq(DMat3::IDENTITY * 2.0, EPS));
    assert!(followed.translation.abs_diff_eq(DVec3::X * 20.0, EPS));
    let attached = frames.end(on_model);
    assert!(attached.matrix3.abs_diff_eq(DMat3::IDENTITY, EPS));
}

/// A model at the plate origin: an Import with `reference`, then a Place with `placing`.
fn placed_model(
    edit: &mut Transaction<'_>,
    plate: ObjectId,
    reference: DVec3,
    placing: &[(&str, Value)],
) -> Result<ObjectId, EditError> {
    let import = edit.insert(
        &kind(IMPORT),
        values(&[
            ("file_name", Value::Text("base.stl".to_owned())),
            (
                "mesh",
                Value::Mesh(Mesh::new(Vec::new(), Vec::new()).hash()),
            ),
            ("reference_point", Value::Point3(reference)),
        ]),
    )?;
    let mut settings = values(placing);
    settings.extend(values(&[("input", Value::Ref(Some(import)))]));
    let place = edit.insert(&kind(PLACE), settings)?;
    edit.insert(
        &kind(MODEL),
        values(&[
            ("plate", Value::Ref(Some(plate))),
            ("last", Value::Ref(Some(place))),
        ]),
    )
}

#[test]
fn an_attached_model_ignores_its_parents_scale_and_swings_round_its_pivot() {
    let mut types = StepTypes::new();
    crate::register(&mut types);
    let mut catalog = Catalog::new();
    scene::add_scene_kinds(&mut catalog).unwrap();
    types.add_kinds(&mut catalog).unwrap();
    let document = scene::new_document(&catalog);
    let plate = document.objects().next().unwrap().id();
    let mut editor = Editor::from_parts(document, History::default(), Arc::new(catalog));
    let label = Message::parse("test.edit").unwrap();
    let centre = DVec3::new(5.0, 6.0, 7.0);
    let pivot = DVec3::new(1.0, 2.0, 3.0);
    let (on_scaled, on_turned) = editor
        .edit(&label, None, |edit| {
            let factors = ["scale_x", "scale_y", "scale_z"].map(|id| (id, Value::number(2.0)));
            let mut scaling = factors.to_vec();
            scaling.push(("pivot", Value::Point3(centre)));
            let scaled = placed_model(edit, plate, centre, &scaling)?;
            let turning = [
                ("turn", Value::Rotation(DVec3::new(0.0, 0.0, FRAC_PI_2))),
                ("pivot", Value::Point3(pivot)),
            ];
            let turned = placed_model(edit, plate, centre, &turning)?;
            let on_scaled = model(edit, plate, Some(scaled), 1.0)?;
            let on_turned = model(edit, plate, Some(turned), 1.0)?;
            Ok::<_, EditError>((on_scaled, on_turned))
        })
        .unwrap();

    let frames = Frames::of(editor.document(), &types);
    let offset = DAffine3::from_translation(DVec3::new(10.0, 0.0, 0.0));
    assert!(frames.end(on_scaled).abs_diff_eq(offset, EPS));
    let round_pivot = DAffine3::from_translation(pivot)
        * DAffine3::from_rotation_z(FRAC_PI_2)
        * DAffine3::from_translation(-pivot);
    assert!(frames.end(on_turned).abs_diff_eq(round_pivot * offset, EPS));
}
