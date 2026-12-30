// SPDX-License-Identifier: AGPL-3.0-only
//! The results entry: the saved supports to and from JSON.
//!
//! The entry holds one result a line, `{"key": HEX, "versions": HEX, "set": SET, "facts": "...",
//! "warnings": [MESSAGE]}`, where `SET` is the `serde` form of a `SupportSet`. A field about fins
//! that a line lacks takes its default, that of a set with no fins.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use vulcan_support::SupportSet;

use super::values;
use crate::eval::SavedSupports;

/// The name of the results entry.
pub(super) const ENTRY: &str = "results.json";

/// One line of the entry.
#[derive(Serialize, Deserialize)]
struct Line<'a> {
    key: String,
    versions: String,
    set: Cow<'a, SupportSet>,
    facts: Cow<'a, str>,
    warnings: Vec<Json>,
}

/// What tells one line from another.
#[derive(Deserialize)]
struct Name {
    key: String,
    versions: String,
}

/// Gives `object` each of `defaults` it lacks.
fn fill(object: &mut Json, defaults: &[(&str, Json)]) {
    if let Some(object) = object.as_object_mut() {
        for (name, value) in defaults {
            object
                .entry((*name).to_owned())
                .or_insert_with(|| value.clone());
        }
    }
}

/// Gives the description in `set` the fields about fins it lacks: no fins, and in each support
/// type the values a new support type starts with.
fn fill_fins(set: &mut Json) {
    let size = [
        ("tines", json!(true)),
        ("gap_mm", json!(0.6)),
        ("tine_distance_mm", json!(4.0)),
    ];
    let lists: [(&str, &[(&str, Json)]); 3] = [
        ("types", &size),
        (
            "rules",
            &[("fins", json!(0)), ("fin_layer_mm2", json!(0.0))],
        ),
        ("edits", &[("missing_mm", json!(0.0))]),
    ];
    fill(set, &[("fins", json!([])), ("fin_ends", json!([]))]);
    for (list, defaults) in lists {
        for each in set
            .get_mut(list)
            .and_then(Json::as_array_mut)
            .into_iter()
            .flatten()
        {
            fill(each, defaults);
        }
    }
    let groups = set.get_mut("groups").and_then(Json::as_array_mut);
    for group in groups.into_iter().flatten() {
        if let Some(of) = group.get_mut("size") {
            fill(of, &size);
        }
    }
}

/// The bytes of the entry.
pub(super) fn to_bytes(results: &[SavedSupports]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for result in results {
        let line = Line {
            key: result.key.to_hex().to_string(),
            versions: result.versions.to_hex().to_string(),
            set: Cow::Borrowed(&result.set),
            facts: Cow::Borrowed(&result.facts),
            warnings: result
                .warnings
                .iter()
                .map(values::message_to_json)
                .collect(),
        };
        serde_json::to_writer(&mut bytes, &line)
            .expect("a description has only text keys, and memory takes every write");
        bytes.push(b'\n');
    }
    bytes
}

/// The lines of the entry that hold anything.
fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
}

/// Reads the results, or `None` when one of them cannot be read.
pub(super) fn from_bytes(bytes: &[u8]) -> Option<Vec<SavedSupports>> {
    lines(bytes)
        .map(|line| {
            let mut line: Json = serde_json::from_slice(line).ok()?;
            fill_fins(line.get_mut("set")?);
            let line: Line = serde_json::from_value(line).ok()?;
            Some(SavedSupports {
                key: blake3::Hash::from_hex(&line.key).ok()?,
                versions: blake3::Hash::from_hex(&line.versions).ok()?,
                set: Arc::new(line.set.into_owned()),
                facts: line.facts.into_owned(),
                warnings: line
                    .warnings
                    .iter()
                    .map(values::message_from_json)
                    .collect::<Option<_>>()?,
            })
        })
        .collect()
}

/// The keys and versions of the lines in `bytes`, or `None` when a line has none.
pub(super) fn names(bytes: &[u8]) -> Option<BTreeSet<(String, String)>> {
    lines(bytes)
        .map(|line| {
            let name: Name = serde_json::from_slice(line).ok()?;
            Some((name.key, name.versions))
        })
        .collect()
}

/// The keys and versions of `results`.
pub(super) fn names_of(results: &[SavedSupports]) -> BTreeSet<(String, String)> {
    results
        .iter()
        .map(|result| {
            let key = result.key.to_hex().to_string();
            (key, result.versions.to_hex().to_string())
        })
        .collect()
}
