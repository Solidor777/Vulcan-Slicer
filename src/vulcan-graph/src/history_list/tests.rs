// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the history list.

use std::sync::Arc;

use super::*;
use crate::{Catalog, Editor, KindId, KindSchema, ParamSchema, ParamValues};

/// The kind of the objects the edits add.
fn note() -> KindId {
    KindId::parse("geo.note").unwrap()
}

/// Records one edit that adds a note.
fn add_note(editor: &mut Editor) {
    let label = Message::parse("geo.add").unwrap();
    editor
        .edit(&label, None, |tx| tx.insert(&note(), ParamValues::new()))
        .unwrap();
}

/// Four undone edits followed by a new one fold into one side branch of four.
#[test]
fn a_new_edit_after_a_jump_folds_the_old_entries() {
    let mut catalog = Catalog::new();
    catalog
        .add_kind(KindSchema {
            id: note(),
            label: "Note".to_owned(),
            params: ParamSchema::new(Vec::new()).unwrap(),
        })
        .unwrap();
    let mut editor = Editor::new(Arc::new(catalog));
    for _ in 0..5 {
        add_note(&mut editor);
    }
    for _ in 0..4 {
        editor.undo().unwrap();
    }
    add_note(&mut editor);

    let rows = history_rows(editor.history(), &BTreeSet::new());

    let folded: Vec<usize> = rows
        .iter()
        .filter_map(|row| match row {
            HistoryRow::SideBranch { count, .. } => Some(*count),
            HistoryRow::Entry { .. } => None,
        })
        .collect();
    assert_eq!(folded, [4]);
    // The start, the kept edit, the fold row and the new edit.
    assert_eq!(rows.len(), 4);
}
