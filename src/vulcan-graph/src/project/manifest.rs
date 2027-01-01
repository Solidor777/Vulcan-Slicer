// SPDX-License-Identifier: GPL-3.0-only
//! The manifest entry: the format's name and version, and the program that wrote the file.

use std::path::Path;

use serde_json::json;

use super::{ProjectError, file_name, values};

/// The name of the manifest entry.
pub(super) const ENTRY: &str = "manifest.json";

/// The name that marks a project file.
const FORMAT: &str = "vulcan";

/// The version of the layout this program writes.
const VERSION: u64 = 6;

/// The oldest version of the layout this program reads. A file of it lacks settings, which take
/// their defaults as it is read.
const OLDEST_VERSION: u64 = 4;

/// The oldest version of a program that can read what this one writes.
const OLDEST_READER: u64 = 6;

/// The bytes of the manifest of a file this program writes.
pub(super) fn to_json() -> Vec<u8> {
    values::bytes(&json!({
        "format": FORMAT,
        "version": VERSION,
        "oldest_reader": OLDEST_READER,
        "program": env!("CARGO_PKG_VERSION"),
    }))
}

/// Refuses a file that is not a project, one only a newer program can read, or one of a layout
/// older than the oldest this program reads.
pub(super) fn check(bytes: &[u8], path: &Path) -> Result<(), ProjectError> {
    let manifest = values::parse(bytes);
    let (version, oldest_reader) = manifest
        .as_ref()
        .filter(|manifest| manifest["format"] == FORMAT)
        .and_then(|manifest| {
            Some((
                manifest["version"].as_u64()?,
                manifest["oldest_reader"].as_u64()?,
            ))
        })
        .ok_or_else(|| ProjectError::NotProject {
            file: file_name(path),
        })?;
    if oldest_reader > VERSION {
        return Err(ProjectError::Newer);
    }
    if version < OLDEST_VERSION {
        return Err(ProjectError::Older);
    }
    Ok(())
}
