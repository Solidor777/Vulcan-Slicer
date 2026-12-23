// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the schema catalog.

use super::*;
use crate::ParamSchema;

/// A kind registers once.
#[test]
fn kind_names_are_unique() {
    let note = KindSchema {
        id: KindId::parse("geo.note").unwrap(),
        label: "Note".into(),
        params: ParamSchema::empty(),
    };
    let mut catalog = Catalog::new();
    assert_eq!(catalog.add_kind(note.clone()), Ok(()));
    assert_eq!(
        catalog.add_kind(note.clone()),
        Err(CatalogError::DuplicateKind(note.id.clone()))
    );
    assert_eq!(catalog.kind(&note.id), Some(&note));
    assert_eq!(catalog.kinds().count(), 1);
}
