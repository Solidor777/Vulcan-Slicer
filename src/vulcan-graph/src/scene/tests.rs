// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use glam::DAffine3;

use super::*;
use crate::History;
use crate::step::{InputDef, PlacementStep, StepType, StepTypes, Work};

/// A step that changes nothing, with or without an input.
struct Still {
    schema: KindSchema,
    inputs: Vec<InputDef>,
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
fn a_parent_loop_and_a_step_loop_are_refused() {
    let mut types = StepTypes::new();
    for (id, takes_input) in [(IMPORT, false), (PLACE, true)] {
        let input = InputDef {
            name: param("input"),
            label: "Input".to_owned(),
            needed: true,
        };
        types.add(Arc::new(Still {
            schema: KindSchema {
                id: kind(id),
                label: id.to_owned(),
                params: ParamSchema::empty(),
            },
            inputs: takes_input.then_some(input).into_iter().collect(),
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
        check_connect(document, &catalog, third, second, &input),
        looped
    );
    assert_eq!(
        check_move_step(document, &catalog, second, Some(second)),
        looped
    );
    let import_first = Err(refusal(IMPORT_FIRST));
    assert_eq!(
        check_connect(document, &catalog, third, first, &input),
        import_first
    );
    assert_eq!(
        check_move_step(document, &catalog, first, Some(second)),
        import_first
    );
}
