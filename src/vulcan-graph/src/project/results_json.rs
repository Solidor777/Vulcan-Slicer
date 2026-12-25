// SPDX-License-Identifier: AGPL-3.0-only
//! The results entry: the saved supports to and from JSON.
//!
//! The entry holds one result a line, `{"key": HEX, "version": 1, "set": SET, "facts": "...",
//! "warnings": [{"key": "...", "args": {"<name>": VALUE}}]}`, where `SET` is the `serde` form of a
//! `SupportSet`.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use vulcan_support::SupportSet;

use super::values;
use crate::eval::SavedSupports;
use crate::{Message, QualifiedName};

/// The name of the results entry.
pub(super) const ENTRY: &str = "results.json";

/// One line of the entry.
#[derive(Serialize, Deserialize)]
struct Line<'a> {
    key: String,
    version: u32,
    set: Cow<'a, SupportSet>,
    facts: Cow<'a, str>,
    warnings: Vec<Json>,
}

/// What tells one line from another.
#[derive(Deserialize)]
struct Name {
    key: String,
    version: u32,
}

/// The bytes of the entry.
pub(super) fn to_bytes(results: &[SavedSupports]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for result in results {
        let line = Line {
            key: result.key.to_hex().to_string(),
            version: result.version,
            set: Cow::Borrowed(&result.set),
            facts: Cow::Borrowed(&result.facts),
            warnings: result
                .warnings
                .iter()
                .map(|warning| {
                    json!({
                        "key": warning.key().to_string(),
                        "args": values::map_to_json(warning.args()),
                    })
                })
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
            let line: Line = serde_json::from_slice(line).ok()?;
            Some(SavedSupports {
                key: blake3::Hash::from_hex(&line.key).ok()?,
                version: line.version,
                set: Arc::new(line.set.into_owned()),
                facts: line.facts.into_owned(),
                warnings: line
                    .warnings
                    .iter()
                    .map(message_from_json)
                    .collect::<Option<_>>()?,
            })
        })
        .collect()
}

fn message_from_json(json: &Json) -> Option<Message> {
    let key = QualifiedName::parse(json["key"].as_str()?).ok()?;
    let args = values::map_from_json(&json["args"])?;
    Some(
        args.into_iter()
            .fold(Message::new(key), |message, (name, value)| {
                message.with_arg(name, value)
            }),
    )
}

/// The keys and versions of the lines in `bytes`, or `None` when a line has none.
pub(super) fn names(bytes: &[u8]) -> Option<BTreeSet<(String, u32)>> {
    lines(bytes)
        .map(|line| {
            let name: Name = serde_json::from_slice(line).ok()?;
            Some((name.key, name.version))
        })
        .collect()
}

/// The keys and versions of `results`.
pub(super) fn names_of(results: &[SavedSupports]) -> BTreeSet<(String, u32)> {
    results
        .iter()
        .map(|result| (result.key.to_hex().to_string(), result.version))
        .collect()
}
