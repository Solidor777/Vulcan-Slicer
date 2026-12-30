// SPDX-License-Identifier: GPL-3.0-only
//! The history entry: the tree of edits to and from JSON.
//!
//! The entry is `{"recorded": 2, "current": 2, "first": 1, "entries": [ENTRY, ...]}` with entries
//! oldest first. An entry is `{"id": 2, "parent": 1, "time_ms": 0, "label": LABEL, "ops": [OP, ...],
//! "next": null, "replaced_next": null}`. A label is `{"key": "graph.add", "args": {...}}`: the key
//! and the arguments are stored and never rendered text. An operation is `{"insert": RECORD}`,
//! `{"remove": RECORD}` or `{"set": {"id": 1, "param": "width", "old": VALUE, "new": VALUE}}`.

use std::collections::BTreeMap;

use serde_json::{Value as Json, json};

use super::records_json::{object_from_json, object_to_json};
use super::values;
use crate::history::Op;
use crate::{Catalog, Document, Entry, EntryId, History, ParamName, ParamSchema};

/// The name of the history entry.
pub(super) const ENTRY: &str = "history.json";

/// The JSON form of an operation.
fn op_to_json(op: &Op) -> Json {
    match op {
        Op::Insert(object) => json!({ "insert": object_to_json(object) }),
        Op::Remove(object) => json!({ "remove": object_to_json(object) }),
        Op::Set { id, name, old, new } => json!({ "set": {
            "id": id.raw(),
            "param": name.as_str(),
            "old": values::value_to_json(old),
            "new": values::value_to_json(new),
        } }),
    }
}

/// Reads an operation.
fn op_from_json(json: &Json, catalog: &Catalog) -> Option<Op> {
    let form = json.as_object().filter(|form| form.len() == 1)?;
    let (key, inner) = form.iter().next()?;
    Some(match key.as_str() {
        "insert" => Op::Insert(object_from_json(inner, catalog)?),
        "remove" => Op::Remove(object_from_json(inner, catalog)?),
        "set" => Op::Set {
            id: values::object_id(&inner["id"])?,
            name: ParamName::new(inner["param"].as_str()?).ok()?,
            old: values::value_from_json(&inner["old"])?,
            new: values::value_from_json(&inner["new"])?,
        },
        _ => return None,
    })
}

/// The JSON form of one entry.
fn entry_to_json(entry: &Entry) -> Json {
    json!({
        "id": entry.id.raw(),
        "parent": entry.parent.map(EntryId::raw),
        "time_ms": entry.time_ms,
        "label": values::message_to_json(&entry.label),
        "ops": entry.ops.iter().map(op_to_json).collect::<Vec<_>>(),
        "next": entry.next.map(EntryId::raw),
        "replaced_next": entry.replaced_next.map(EntryId::raw),
    })
}

/// Reads an entry number that may be absent, which is JSON null.
fn link(json: &Json) -> Option<Option<EntryId>> {
    if json.is_null() {
        return Some(None);
    }
    EntryId::from_raw(json.as_u64()?).map(Some)
}

/// Reads one entry. Its parent was recorded before it and its children after it, so a walk along
/// either always ends.
fn entry_from_json(json: &Json, catalog: &Catalog) -> Option<Entry> {
    let id = EntryId::from_raw(json["id"].as_u64()?)?;
    let parent = link(&json["parent"])?;
    let next = link(&json["next"])?;
    let replaced_next = link(&json["replaced_next"])?;
    if parent.is_some_and(|parent| parent >= id) || next.is_some_and(|next| next <= id) {
        return None;
    }
    let label = values::message_from_json(&json["label"])?;
    let ops = json["ops"]
        .as_array()?
        .iter()
        .map(|op| op_from_json(op, catalog))
        .collect::<Option<_>>()?;
    Some(Entry {
        id,
        parent,
        time_ms: json["time_ms"].as_u64()?,
        label,
        ops,
        next,
        replaced_next,
    })
}

/// Gives the values of each set operation the defaults of the settings they lack, as the records
/// take them, so that a walk through the history meets the values the records hold. `document`
/// and the records that `entries` insert or remove tell the kind of each object.
fn fill_sets(entries: &mut BTreeMap<EntryId, Entry>, document: &Document, catalog: &Catalog) {
    let mut kinds: BTreeMap<_, _> = document
        .objects()
        .map(|object| (object.id(), object.kind().clone()))
        .collect();
    for op in entries.values().flat_map(|entry| &entry.ops) {
        if let Op::Insert(object) | Op::Remove(object) = op {
            kinds.insert(object.id(), object.kind().clone());
        }
    }
    for op in entries.values_mut().flat_map(|entry| &mut entry.ops) {
        let Op::Set { id, name, old, new } = op else {
            continue;
        };
        let def = kinds
            .get(id)
            .and_then(|kind| catalog.kind(kind))
            .and_then(|schema| schema.params.get(name));
        // A schema of this one setting fills the items of its list as a record's schema does.
        let Some(Ok(alone)) = def.map(|def| ParamSchema::new(vec![def.clone()])) else {
            continue;
        };
        for value in [old, new] {
            let given = [(name.clone(), value.clone())].into();
            let filled = alone.resolve(&given).ok();
            if let Some(filled) = filled.and_then(|mut filled| filled.remove(name)) {
                *value = filled;
            }
        }
    }
}

/// The JSON form of `history`.
pub(super) fn to_json(history: &History) -> Json {
    json!({
        "recorded": history.recorded,
        "current": history.current.map(EntryId::raw),
        "first": history.first.map(EntryId::raw),
        "entries": history.entries().map(entry_to_json).collect::<Vec<_>>(),
    })
}

/// Reads the history of `document`, or `None` when it cannot be read or its current entry is not
/// in it.
pub(super) fn from_json(json: &Json, document: &Document, catalog: &Catalog) -> Option<History> {
    let mut entries = BTreeMap::new();
    for item in json["entries"].as_array()? {
        let entry = entry_from_json(item, catalog)?;
        entries.insert(entry.id, entry);
    }
    fill_sets(&mut entries, document, catalog);
    let current = link(&json["current"])?;
    if current.is_some_and(|current| !entries.contains_key(&current)) {
        return None;
    }
    Some(History {
        entries,
        current,
        first: link(&json["first"])?,
        recorded: json["recorded"].as_u64()?,
    })
}
