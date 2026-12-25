// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::DAffine3;

use super::*;
use crate::History;
use crate::step::{Carries, InputDef, InputFrom, PlacementStep, StepType, StepTypes, Work};

/// A step that changes nothing, with or without an input.
struct Still {
    schema: KindSchema,
    inputs: Vec<InputDef>,
    makes: Carries,
}

impl StepType for Still {
    fn schema(&self) -> &KindSchema {
        &self.schema
    }

    fn version(&self) -> u32 {
        1
    }

    fn inputs(&self) -> &[InputDef] {
        &self.inputs
    }

    fn makes(&self) -> Carries {
        self.makes
    }

    fn work(&self) -> Work<'_> {
        Work::Placement(self)
    }
}

impl PlacementStep for Still {
    fn matrix(&self, _: &ParamValues, _: DAffine3) -> DAffine3 {
        DAffine3::IDENTITY
    }
}

#[test]
fn moving_a_shared_step_leaves_the_other_models_chain_whole() {
    let mut types = StepTypes::new();
    let input = InputDef {
        name: param("input"),
        label: "Input".to_owned(),
        needed: true,
        carries: Carries::Bodies,
        from: InputFrom::Step,
    };
    types.add(Arc::new(Still {
        schema: KindSchema {
            id: kind(PLACE),
            label: PLACE.to_owned(),
            params: ParamSchema::empty(),
        },
        inputs: vec![input],
        makes: Carries::Bodies,
    }));
    let mut catalog = Catalog::new();
    add_scene_kinds(&mut catalog).unwrap();
    types.add_kinds(&mut catalog).unwrap();
    let document = new_document(&catalog);
    let plate = document.objects().next().unwrap().id();
    let mut editor = Editor::from_parts(document, History::default(), Arc::new(catalog));
    // One model is three steps; the other shares the first two and ends in its own.
    let (model, other, [first, second, third, own]) = editor
        .edit(&refusal("test.edit"), None, |edit| {
            let step = |edit: &mut Transaction<'_>, input, label: &str| {
                let values = ParamValues::from([
                    (param("input"), Value::Ref(input)),
                    (param("label"), Value::Text(label.to_owned())),
                ]);
                edit.insert(&kind(PLACE), values)
            };
            let first = step(edit, None, "first")?;
            let second = step(edit, Some(first), "second")?;
            let third = step(edit, Some(second), "third")?;
            let own = step(edit, Some(second), "own")?;
            let model = |edit: &mut Transaction<'_>, last| {
                let values = ParamValues::from([
                    (param("plate"), Value::Ref(Some(plate))),
                    (param("last"), Value::Ref(Some(last))),
                ]);
                edit.insert(&kind(MODEL), values)
            };
            let models = (model(edit, third)?, model(edit, own)?);
            Ok::<_, EditError>((models.0, models.1, [first, second, third, own]))
        })
        .unwrap();

    editor
        .edit(&refusal("test.edit"), None, |edit| {
            insert_step(edit, model, second, Some(third))
        })
        .unwrap();

    let document = editor.document();
    assert_eq!(steps_of(document, model), [first, third, second]);
    let chain = steps_of(document, other);
    let labels: Vec<&Value> = chain
        .iter()
        .map(|&step| {
            let object = document.object(step).unwrap();
            object.value(&param("label")).unwrap()
        })
        .collect();
    let expected = ["first", "second", "own"].map(|label| Value::Text(label.to_owned()));
    assert_eq!(labels, expected.iter().collect::<Vec<_>>());
    assert_eq!((chain[0], chain[2]), (first, own));
}

#[test]
fn a_parent_loop_and_a_step_loop_are_refused() {
    let mut types = StepTypes::new();
    for (id, takes_input) in [(IMPORT, false), (PLACE, true)] {
        let input = InputDef {
            name: param("input"),
            label: "Input".to_owned(),
            needed: true,
            carries: Carries::Bodies,
            from: InputFrom::Step,
        };
        types.add(Arc::new(Still {
            schema: KindSchema {
                id: kind(id),
                label: id.to_owned(),
                params: ParamSchema::empty(),
            },
            inputs: takes_input.then_some(input).into_iter().collect(),
            makes: Carries::Bodies,
        }));
    }
    let mut catalog = Catalog::new();
    add_scene_kinds(&mut catalog).unwrap();
    types.add_kinds(&mut catalog).unwrap();
    let document = new_document(&catalog);
    let plate = document.objects().next().unwrap().id();
    let catalog = Arc::new(catalog);
    let mut editor = Editor::from_parts(document, History::default(), catalog.clone());
    let (first, second, third, outer, inner) = editor
        .edit(&refusal("test.edit"), None, |edit| {
            let step = |edit: &mut Transaction<'_>, id: &str, input: Option<ObjectId>| {
                let values = input
                    .map(|input| (param("input"), Value::Ref(Some(input))))
                    .into_iter()
                    .collect();
                edit.insert(&kind(id), values)
            };
            let first = step(edit, IMPORT, None)?;
            let second = step(edit, PLACE, Some(first))?;
            let third = step(edit, PLACE, Some(second))?;
            let group = |edit: &mut Transaction<'_>, parent: Option<ObjectId>| {
                let values = ParamValues::from([
                    (param("plate"), Value::Ref(Some(plate))),
                    (param("parent"), Value::Ref(parent)),
                ]);
                edit.insert(&kind(GROUP), values)
            };
            let outer = group(edit, None)?;
            let inner = group(edit, Some(outer))?;
            Ok::<_, EditError>((first, second, third, outer, inner))
        })
        .unwrap();
    let document = editor.document();
    let input = param("input");

    let looped = Err(refusal(LOOP));
    assert_eq!(check_parent(document, outer, Some(inner)), looped);
    assert_eq!(
        check_connect(document, &types, third, second, &input),
        looped
    );
    assert_eq!(
        check_move_step(document, &catalog, second, Some(second)),
        looped
    );
    let import_first = Err(refusal(IMPORT_FIRST));
    assert_eq!(
        check_connect(document, &types, third, first, &input),
        import_first
    );
    assert_eq!(
        check_move_step(document, &catalog, first, Some(second)),
        import_first
    );
}

#[test]
fn a_link_that_carries_layers_is_refused_by_a_bodies_input() {
    let mut types = StepTypes::new();
    for (id, makes) in [(SLICE, Carries::Layers), (PLACE, Carries::Bodies)] {
        let input = InputDef {
            name: param("input"),
            label: "Input".to_owned(),
            needed: true,
            carries: Carries::Bodies,
            from: InputFrom::Step,
        };
        types.add(Arc::new(Still {
            schema: KindSchema {
                id: kind(id),
                label: id.to_owned(),
                params: ParamSchema::empty(),
            },
            inputs: vec![input],
            makes,
        }));
    }
    let mut catalog = Catalog::new();
    add_scene_kinds(&mut catalog).unwrap();
    types.add_kinds(&mut catalog).unwrap();
    let mut editor = Editor::new(Arc::new(catalog));
    let (slice, place) = editor
        .edit(&refusal("test.edit"), None, |edit| {
            let slice = edit.insert(&kind(SLICE), ParamValues::new())?;
            let place = edit.insert(&kind(PLACE), ParamValues::new())?;
            Ok::<_, EditError>((slice, place))
        })
        .unwrap();

    let refused = check_connect(editor.document(), &types, slice, place, &param("input"));

    assert_eq!(refused.unwrap_err().key(), refusal(CARRIES).key());
}

#[test]
fn a_wire_into_a_step_of_an_unknown_type_is_allowed() {
    let types = StepTypes::new();
    let mut catalog = Catalog::new();
    add_scene_kinds(&mut catalog).unwrap();
    let mut editor = Editor::new(Arc::new(catalog));
    let (from, to) = editor
        .edit(&refusal("test.edit"), None, |edit| {
            let from = edit.insert(&kind(FOLD), ParamValues::new())?;
            let to = edit.insert(&kind(FOLD), ParamValues::new())?;
            Ok::<_, EditError>((from, to))
        })
        .unwrap();

    let allowed = check_connect(editor.document(), &types, from, to, &param("input"));

    assert_eq!(allowed, Ok(()));
}
