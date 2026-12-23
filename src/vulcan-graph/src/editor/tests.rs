// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the editor: recorded edits, rollback, the history tree, gesture coalescing and the
//! modified flag.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use crate::{
    Catalog, Document, GestureId, KindId, KindSchema, Message, ObjectId, ParamDef, ParamName,
    ParamSchema, ParamType, ParamValues, Unit, Value,
};

/// The parameter name `name`.
fn p(name: &str) -> ParamName {
    ParamName::new(name).unwrap()
}

/// A message with the key `key` and no arguments.
fn msg(key: &str) -> Message {
    Message::parse(key).unwrap()
}

/// The id of the note kind.
fn note() -> KindId {
    KindId::parse("geo.note").unwrap()
}

/// A parameter definition with a default.
fn def(name: &str, ty: ParamType, default: Value) -> ParamDef {
    ParamDef {
        name: p(name),
        label: name.to_owned(),
        ty,
        default: Some(default),
        help: String::new(),
    }
}

/// A catalog with `geo.note` (a text, a width in millimetres and an optional reference to another
/// note) and `geo.shape` (a list of references).
fn geo_catalog() -> Arc<Catalog> {
    let text = ParamType::Text {
        multiline: false,
        max_chars: 200,
    };
    let width = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.0,
        max: 10_000.0,
    };
    let anchor = ParamType::Ref {
        kinds: vec![note()],
        optional: true,
    };
    let mut catalog = Catalog::new();
    for (id, params) in [
        (
            "geo.note",
            vec![
                def("text", text, Value::Text(String::new())),
                def("width", width, Value::mm(10.0)),
                def("anchor", anchor, Value::Ref(None)),
            ],
        ),
        (
            "geo.shape",
            vec![def(
                "parts",
                ParamType::RefList { kinds: vec![] },
                Value::RefList(vec![]),
            )],
        ),
    ] {
        catalog
            .add_kind(KindSchema {
                id: KindId::parse(id).unwrap(),
                label: id.to_owned(),
                params: ParamSchema::new(params).unwrap(),
            })
            .unwrap();
    }
    Arc::new(catalog)
}

/// The number of operations in the current history entry.
fn current_ops(editor: &Editor) -> usize {
    let history = editor.history();
    history
        .entry(history.current().unwrap())
        .unwrap()
        .op_count()
}

/// Inserts one note with default values and returns its id.
fn add_note(editor: &mut Editor) -> ObjectId {
    editor
        .edit(&msg("geo.add"), None, |tx| {
            tx.insert(&note(), ParamValues::new())
        })
        .unwrap()
}

/// Sets a note's width, in millimetres, as part of an optional gesture.
fn resize(editor: &mut Editor, id: ObjectId, width_mm: f64, gesture: Option<GestureId>) {
    editor
        .edit(&msg("geo.resize"), gesture, |tx| {
            tx.set(id, &p("width"), Value::mm(width_mm))
        })
        .unwrap();
}

/// Undo returns the content before the edit, redo the content after it, and the id is kept.
#[test]
fn insert_then_undo_and_redo_restore_content_and_ids() {
    let mut editor = Editor::new(geo_catalog());
    let original = editor.document().clone();
    let id = editor
        .edit(&msg("geo.add_note"), None, |tx| {
            tx.insert(&note(), ParamValues::new())
        })
        .unwrap();
    let after = editor.document().clone();
    assert_eq!(editor.history().undo_label(), Some(&msg("geo.add_note")));
    assert_eq!(editor.undo(), Ok(true));
    assert_eq!(editor.document().content(), original.content());
    assert_eq!(editor.history().redo_label(), Some(&msg("geo.add_note")));
    assert_eq!(editor.redo(), Ok(true));
    assert_eq!(editor.document().content(), after.content());
    assert_eq!(
        editor
            .document()
            .object(id)
            .map(|o| o.value(&p("width")).cloned()),
        Some(Some(Value::mm(10.0)))
    );
    assert_eq!(editor.undo(), Ok(true));
    assert_eq!(editor.undo(), Ok(false));
    assert_eq!(editor.redo(), Ok(true));
    assert_eq!(editor.redo(), Ok(false));
}

/// An edit whose closure fails leaves the document and the history as they were.
#[test]
fn failed_edit_rolls_back_and_records_nothing() {
    let mut editor = Editor::new(geo_catalog());
    let missing = ObjectId::from_raw(999).unwrap();
    let result: Result<(), EditError> = editor.edit(&msg("geo.two_steps"), None, |tx| {
        tx.insert(&note(), ParamValues::new())?;
        tx.set(missing, &p("text"), Value::Text("x".into()))
    });
    assert_eq!(result, Err(EditError::UnknownObject(missing)));
    assert!(editor.document().is_empty());
    assert_eq!(editor.history().undo_len(), 0);
}

/// A failed edit that set and removed an existing object restores every value.
#[test]
fn failed_edit_restores_sets_and_removals() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let before = editor.document().clone();
    let result: Result<(), EditError> = editor.edit(&msg("geo.rework"), None, |tx| {
        tx.set(id, &p("width"), Value::mm(20.0))?;
        tx.remove(id)?;
        tx.remove(id).map(|_| ())
    });
    assert_eq!(result, Err(EditError::UnknownObject(id)));
    assert_eq!(editor.document().content(), before.content());
    assert_eq!(editor.history().undo_len(), 1);
}

/// The id of an undone insert is not handed out again.
#[test]
fn ids_are_never_reused_after_undo() {
    let mut editor = Editor::new(geo_catalog());
    let first = add_note(&mut editor);
    editor.undo().unwrap();
    let second = add_note(&mut editor);
    assert!(second > first);
}

/// A value outside the schema, a reference to a missing object and an unknown kind are refused.
#[test]
fn set_rejects_schema_violations_and_bad_references() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let before = editor.document().clone();
    let r = editor.edit(&msg("geo.resize"), None, |tx| {
        tx.set(id, &p("width"), Value::mm(-1.0))
    });
    assert!(matches!(r, Err(EditError::Schema { .. })));
    let r = editor.edit(&msg("geo.resize"), None, |tx| {
        tx.set(id, &p("depth"), Value::mm(1.0))
    });
    assert!(matches!(r, Err(EditError::Schema { .. })));
    let missing = ObjectId::from_raw(999).unwrap();
    let r = editor.edit(&msg("geo.anchor"), None, |tx| {
        tx.set(id, &p("anchor"), Value::Ref(Some(missing)))
    });
    assert_eq!(
        r,
        Err(EditError::RefTarget {
            name: p("anchor"),
            target: missing
        })
    );
    let r = editor.edit(&msg("geo.unknown"), None, |tx| {
        tx.insert(&KindId::parse("geo.missing").unwrap(), ParamValues::new())
    });
    assert!(matches!(r, Err(EditError::UnknownKind(_))));
    assert_eq!(editor.document().content(), before.content());
    assert_eq!(editor.history().undo_len(), 1);
}

/// A reference must point at an object of a kind its parameter allows; a list reports its first
/// failing target.
#[test]
fn reference_targets_must_exist_and_have_an_allowed_kind() {
    let mut editor = Editor::new(geo_catalog());
    let shape_kind = KindId::parse("geo.shape").unwrap();
    let first = add_note(&mut editor);
    let shape = editor
        .edit(&msg("geo.add_shape"), None, |tx| {
            tx.insert(&shape_kind, ParamValues::new())
        })
        .unwrap();
    let anchored = ParamValues::from([(p("anchor"), Value::Ref(Some(first)))]);
    let second = editor
        .edit(&msg("geo.add"), None, |tx| tx.insert(&note(), anchored))
        .unwrap();
    assert_eq!(
        editor
            .document()
            .object(second)
            .and_then(|o| o.value(&p("anchor"))),
        Some(&Value::Ref(Some(first)))
    );
    let r = editor.edit(&msg("geo.anchor"), None, |tx| {
        tx.set(first, &p("anchor"), Value::Ref(Some(shape)))
    });
    assert_eq!(
        r,
        Err(EditError::RefTarget {
            name: p("anchor"),
            target: shape
        })
    );
    let missing = ObjectId::from_raw(999).unwrap();
    let r = editor.edit(&msg("geo.group"), None, |tx| {
        tx.set(shape, &p("parts"), Value::RefList(vec![first, missing]))
    });
    assert_eq!(
        r,
        Err(EditError::RefTarget {
            name: p("parts"),
            target: missing
        })
    );
    editor
        .edit(&msg("geo.group"), None, |tx| {
            tx.set(shape, &p("parts"), Value::RefList(vec![first, second]))
        })
        .unwrap();
    assert_eq!(editor.document().objects_of_kind(&note()).count(), 2);
}

/// NaN and both infinities are refused by set and by insert, and nothing is recorded.
#[test]
fn set_and_insert_reject_non_finite_numbers() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            editor.edit(&msg("geo.resize"), None, |tx| tx.set(
                id,
                &p("width"),
                Value::mm(bad)
            )),
            Err(EditError::Schema { .. })
        ));
        let values = ParamValues::from([(p("width"), Value::mm(bad))]);
        assert!(matches!(
            editor.edit(&msg("geo.add"), None, |tx| tx.insert(&note(), values)),
            Err(EditError::Schema { .. })
        ));
    }
    assert_eq!(editor.history().undo_len(), 1);
    assert_eq!(editor.document().len(), 1);
}

/// Removing an object returns it, and undo puts it back unchanged.
#[test]
fn remove_then_undo_restores_the_object() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let before = editor.document().clone();
    let removed = editor
        .edit(&msg("geo.delete"), None, |tx| tx.remove(id))
        .unwrap();
    assert_eq!(removed.id(), id);
    assert_eq!(removed.kind(), &note());
    assert!(editor.document().is_empty());
    assert_eq!(editor.undo(), Ok(true));
    assert_eq!(editor.document().content(), before.content());
    assert_eq!(editor.redo(), Ok(true));
    assert!(editor.document().is_empty());
}

/// Ten edits of one gesture undo together, and the step keeps the first edit's label.
#[test]
fn edits_in_one_gesture_are_one_undo_step() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let g = GestureId::fresh();
    for w in 1..=10 {
        let label = msg("geo.resize").with_arg(p("width"), Value::mm(f64::from(w)));
        editor
            .edit(&label, Some(g), |tx| {
                tx.set(id, &p("width"), Value::mm(f64::from(w)))
            })
            .unwrap();
    }
    assert_eq!(editor.history().undo_len(), 2);
    assert_eq!(
        editor.history().undo_label(),
        Some(&msg("geo.resize").with_arg(p("width"), Value::mm(1.0)))
    );
    editor.undo().unwrap();
    assert_eq!(
        editor
            .document()
            .object(id)
            .and_then(|o| o.value(&p("width"))),
        Some(&Value::mm(10.0))
    );
}

/// Ten thousand updates of one parameter in one gesture leave one operation in the step.
#[test]
fn long_gesture_keeps_one_op_per_parameter() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let g = GestureId::fresh();
    for step in 0..10_000 {
        editor
            .edit(&msg("geo.drag"), Some(g), |tx| {
                tx.set(id, &p("width"), Value::mm(f64::from(step) * 0.1))
            })
            .unwrap();
    }
    assert_eq!(current_ops(&editor), 1);
}

/// A set that joins the gesture of an insert updates the inserted object, and one undo removes it.
#[test]
fn set_in_the_gesture_of_an_insert_folds_into_it() {
    let mut editor = Editor::new(geo_catalog());
    let g = GestureId::fresh();
    let id = editor
        .edit(&msg("geo.add"), Some(g), |tx| {
            tx.insert(&note(), ParamValues::new())
        })
        .unwrap();
    resize(&mut editor, id, 25.0, Some(g));
    assert_eq!(current_ops(&editor), 1);
    editor.undo().unwrap();
    assert!(editor.document().is_empty());
    editor.redo().unwrap();
    assert_eq!(
        editor
            .document()
            .object(id)
            .and_then(|o| o.value(&p("width"))),
        Some(&Value::mm(25.0))
    );
}

/// An undo closes the open gesture, and a different gesture never merges.
#[test]
fn undo_or_another_gesture_starts_a_new_step() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let g = GestureId::fresh();
    resize(&mut editor, id, 20.0, Some(g));
    resize(&mut editor, id, 30.0, Some(GestureId::fresh()));
    assert_eq!(editor.history().undo_len(), 3);
    editor.undo().unwrap();
    resize(&mut editor, id, 40.0, Some(g));
    assert_eq!(editor.history().undo_len(), 3);
    assert_eq!(editor.history().redo_len(), 0);
}

/// An edit that changes nothing adds no undo step.
#[test]
fn no_op_edit_records_nothing() {
    let mut editor = Editor::new(geo_catalog());
    editor
        .edit(&msg("geo.nothing"), None, |_tx| Ok::<(), EditError>(()))
        .unwrap();
    assert_eq!(editor.history().undo_len(), 0);
    let id = add_note(&mut editor);
    editor
        .edit(&msg("geo.same"), None, |tx| {
            tx.set(id, &p("width"), Value::mm(10.0))
        })
        .unwrap();
    assert_eq!(editor.history().undo_len(), 1);
}

/// The document is modified exactly when its state differs from the saved one.
#[test]
fn modified_flag_follows_the_saved_position() {
    let mut editor = Editor::new(geo_catalog());
    assert!(!editor.is_modified());
    let id = add_note(&mut editor);
    assert!(editor.is_modified());
    editor.mark_saved();
    assert!(!editor.is_modified());
    editor.undo().unwrap();
    assert!(editor.is_modified());
    editor.redo().unwrap();
    assert!(!editor.is_modified());
    let g = GestureId::fresh();
    resize(&mut editor, id, 20.0, Some(g));
    editor.mark_saved();
    resize(&mut editor, id, 30.0, Some(g));
    assert!(editor.is_modified());
    editor.mark_saved();
    editor.mark_unsaved();
    assert!(editor.is_modified());
}

/// A history that does not fit its document is refused, and both are kept.
#[test]
fn undo_refuses_an_entry_that_does_not_match_the_document() {
    let mut editor = Editor::new(geo_catalog());
    add_note(&mut editor);
    let mut mismatched =
        Editor::from_parts(Document::new(), editor.history().clone(), geo_catalog());
    assert!(!mismatched.is_modified());
    assert_eq!(mismatched.undo(), Err(EditError::HistoryMismatch));
    assert!(mismatched.document().is_empty());
    assert_eq!(mismatched.history().undo_len(), 1);
    assert!(!mismatched.is_modified());
}

/// A redo entry that does not fit the document is refused the same way.
#[test]
fn redo_refuses_an_entry_that_does_not_match_the_document() {
    let mut editor = Editor::new(geo_catalog());
    add_note(&mut editor);
    let document = editor.document().clone();
    editor.undo().unwrap();
    let mut mismatched =
        Editor::from_parts(document.clone(), editor.history().clone(), geo_catalog());
    assert_eq!(mismatched.redo(), Err(EditError::HistoryMismatch));
    assert_eq!(mismatched.document().content(), document.content());
    assert_eq!(mismatched.history().redo_len(), 1);
}

/// The revision counts applied operations, undo and redo included, and a failed edit leaves it
/// where it was.
#[test]
fn the_revision_counts_applied_operations_and_ignores_failed_edits() {
    let mut editor = Editor::new(geo_catalog());
    let r0 = editor.document().revision();
    let id = add_note(&mut editor);
    assert_eq!(editor.document().revision(), r0 + 1);
    let failed: Result<(), EditError> = editor.edit(&msg("geo.resize"), None, |tx| {
        tx.set(id, &p("width"), Value::mm(2.0))?;
        Err(EditError::UnknownObject(id))
    });
    assert!(failed.is_err());
    assert_eq!(editor.document().revision(), r0 + 1);
    assert_eq!(editor.undo(), Ok(true));
    assert_eq!(editor.document().revision(), r0 + 2);
    assert_eq!(editor.redo(), Ok(true));
    assert_eq!(editor.document().revision(), r0 + 3);
    let before = editor.document().clone();
    assert_eq!(before.revision(), editor.document().revision());
    assert_eq!(Document::new().revision(), 0);
}

/// Cancelling a gesture reverts all its merged edits, leaves no redo step and ignores a second call.
#[test]
fn cancel_gesture_reverts_the_gesture_and_leaves_no_redo() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let before = editor.document().clone();
    let drag = GestureId::fresh();
    for width_mm in [20.0, 30.0, 40.0] {
        resize(&mut editor, id, width_mm, Some(drag));
    }
    assert_eq!(editor.cancel_gesture(drag), Ok(true));
    assert_eq!(editor.document().content(), before.content());
    assert_eq!(editor.history().redo_len(), 0);
    assert_eq!(editor.history().undo_len(), 1);
    assert_eq!(editor.cancel_gesture(drag), Ok(false));
}

/// A gesture that is not the newest edit's is left alone.
#[test]
fn cancel_gesture_ignores_other_gestures() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let first = GestureId::fresh();
    resize(&mut editor, id, 20.0, Some(first));
    resize(&mut editor, id, 30.0, None);
    let before = editor.document().clone();
    assert_eq!(editor.cancel_gesture(first), Ok(false));
    assert_eq!(editor.document().content(), before.content());
    assert_eq!(editor.history().undo_len(), 3);
}

/// No gesture is open at the start, the last edit's gesture is open after it, and undo closes it.
#[test]
fn open_gesture_is_the_gesture_of_the_last_edit_until_undo() {
    let mut editor = Editor::new(geo_catalog());
    assert_eq!(editor.open_gesture(), None);
    let id = add_note(&mut editor);
    let gesture = GestureId::fresh();
    resize(&mut editor, id, 20.0, Some(gesture));
    assert_eq!(editor.open_gesture(), Some(gesture));
    assert_eq!(editor.undo(), Ok(true));
    assert_eq!(editor.open_gesture(), None);
}

/// `before` equals the document taken before the edit, whatever the edit set, inserted or removed.
#[test]
fn before_is_the_document_when_the_transaction_began() {
    let mut editor = Editor::new(geo_catalog());
    let kept = add_note(&mut editor);
    let removed = add_note(&mut editor);
    let original = editor.document().clone();
    let (inserted, before) = editor
        .edit(&msg("geo.mixed"), None, |tx| {
            tx.set(kept, &p("width"), Value::mm(20.0))?;
            tx.set(kept, &p("width"), Value::mm(30.0))?;
            let inserted = tx.insert(&note(), ParamValues::new())?;
            tx.remove(removed)?;
            Ok::<_, EditError>((inserted, tx.before()))
        })
        .unwrap();
    assert_eq!(before.content(), original.content());
    assert!(before.object(inserted).is_none());
    assert!(before.object(removed).is_some());
    assert_eq!(
        before.object(kept).and_then(|o| o.value(&p("width"))),
        Some(&Value::mm(10.0))
    );
}

/// Inserted, set and removed ids are listed once each, ascending.
#[test]
fn touched_lists_inserted_set_and_removed_ids_once_in_order() {
    let mut editor = Editor::new(geo_catalog());
    let a = add_note(&mut editor);
    let c = add_note(&mut editor);
    let (b, ids) = editor
        .edit(&msg("geo.mixed"), None, |tx| {
            let b = tx.insert(&note(), ParamValues::new())?;
            tx.set(a, &p("width"), Value::mm(20.0))?;
            tx.set(a, &p("width"), Value::mm(30.0))?;
            tx.remove(c)?;
            Ok::<_, EditError>((b, tx.touched()))
        })
        .unwrap();
    assert_eq!(ids, vec![a, c, b]);
}

/// A set to the value the object already holds records nothing, so nothing is touched.
#[test]
fn a_set_to_the_same_value_touches_nothing() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let touched = editor
        .edit(&msg("geo.same"), None, |tx| {
            tx.set(id, &p("width"), Value::mm(10.0))?;
            Ok::<_, EditError>(tx.touched())
        })
        .unwrap();
    assert!(touched.is_empty());
}

/// A repeatable stream of pseudo-random numbers (Marsaglia, "Xorshift RNGs", 2003).
struct Xorshift(u64);

impl Xorshift {
    /// The next number below `bound`.
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

/// Every entry of a branched history gives back the project as it was when the entry was made.
#[test]
fn a_jump_to_any_entry_gives_the_project_of_that_time() {
    let mut editor = Editor::new(geo_catalog());
    let mut random = Xorshift(0x5eed);
    let mut copies = BTreeMap::from([(None, editor.document().clone())]);
    for step in 0..300 {
        let ids: Vec<ObjectId> = editor.document().objects().map(|o| o.id()).collect();
        let pick = ids.get(random.below(ids.len().max(1))).copied();
        match (random.below(5), pick) {
            (0, _) => {
                let entries: Vec<_> = copies.keys().copied().collect();
                let to = entries[random.below(entries.len())];
                editor.jump(to).unwrap();
                assert_eq!(editor.document().content(), copies[&to].content());
                continue;
            }
            (1, Some(id)) => {
                editor
                    .edit(&msg("geo.delete"), None, |tx| tx.remove(id))
                    .unwrap();
            }
            (2 | 3, Some(id)) => resize(&mut editor, id, f64::from(step) + 100.0, None),
            _ => {
                add_note(&mut editor);
            }
        }
        copies.insert(editor.history().current(), editor.document().clone());
    }
    let parents: Vec<_> = editor
        .history()
        .entries()
        .map(|entry| entry.parent())
        .collect();
    assert!(
        parents
            .iter()
            .enumerate()
            .any(|(i, parent)| parents[..i].contains(parent)),
        "the history branches"
    );
    assert_eq!(copies.len(), parents.len() + 1);
    for (&entry, copy) in &copies {
        editor.jump(entry).unwrap();
        assert_eq!(editor.document().content(), copy.content());
    }
}

/// Cancelling a gesture brings back every value it changed and removes its entry.
#[test]
fn a_cancelled_gesture_restores_every_value_and_leaves_no_entry() {
    let mut editor = Editor::new(geo_catalog());
    let first = add_note(&mut editor);
    let second = add_note(&mut editor);
    let before = editor.document().clone();
    let current = editor.history().current();
    let drag = GestureId::fresh();
    for width_mm in [20.0, 30.0] {
        resize(&mut editor, first, width_mm, Some(drag));
        resize(&mut editor, second, width_mm, Some(drag));
    }
    assert_eq!(editor.cancel_gesture(drag), Ok(true));
    assert_eq!(editor.document().content(), before.content());
    assert_eq!(editor.history().current(), current);
    assert_eq!(editor.history().next(), None);
    assert_eq!(editor.history().entries().count(), 2);
}

/// Five edits of one gesture make one history entry.
#[test]
fn five_edits_in_one_gesture_are_one_entry() {
    let mut editor = Editor::new(geo_catalog());
    let id = add_note(&mut editor);
    let drag = GestureId::fresh();
    for width_mm in [20.0, 30.0, 40.0, 50.0, 60.0] {
        resize(&mut editor, id, width_mm, Some(drag));
    }
    assert_eq!(editor.history().entries().count(), 2);
}
