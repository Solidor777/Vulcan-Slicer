// SPDX-License-Identifier: GPL-3.0-only
//! The graph entry: the records to and from JSON.
//!
//! The entry is `{"next_id": 3, "records": [RECORD, ...]}` with records in ascending id order, and a
//! record is `{"id": 1, "kind": "step.place", "values": {"<parameter>": VALUE, ...}}`.

use serde_json::{Value as Json, json};

use super::values;
use crate::{Catalog, Document, KindId, Object};

/// The name of the graph entry.
pub(super) const ENTRY: &str = "graph.json";

/// The JSON form of one record.
pub(super) fn object_to_json(object: &Object) -> Json {
    json!({
        "id": object.id().raw(),
        "kind": object.kind().to_string(),
        "values": values::map_to_json(object.values()),
    })
}

/// Reads one record. A record of a kind in `catalog` is checked against its schema and takes the
/// defaults of the settings it lacks; a record of any other kind is taken as stored.
pub(super) fn object_from_json(json: &Json, catalog: &Catalog) -> Option<Object> {
    let id = values::object_id(&json["id"])?;
    let kind = KindId::parse(json["kind"].as_str()?).ok()?;
    let mut values = values::map_from_json(&json["values"])?;
    if let Some(schema) = catalog.kind(&kind) {
        values = schema.params.resolve(&values).ok()?;
    }
    Some(Object::new(id, kind, values))
}

/// The JSON form of the records of `document`.
pub(super) fn to_json(document: &Document) -> Json {
    json!({
        "next_id": document.next_id().raw(),
        "records": document.objects().map(object_to_json).collect::<Vec<_>>(),
    })
}

/// Reads the records, or `None` when one of them cannot be read or two share an id.
pub(super) fn from_json(json: &Json, catalog: &Catalog) -> Option<Document> {
    let mut document = Document::new();
    for record in json["records"].as_array()? {
        if !document.insert_object(object_from_json(record, catalog)?) {
            return None;
        }
    }
    document.restore_next_id(values::object_id(&json["next_id"])?);
    document.restore_revision(0);
    Some(document)
}
