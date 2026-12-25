// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! A zip archive of a model file, read an entry at a time: a 3MF package or a zipped AMF.

use std::borrow::Cow;
use std::io::{BufReader, Read, Seek};

use zip::ZipArchive;

/// Most bytes one part of the container may say it expands to. Every zip reader sizes a buffer from
/// the stated length, so a file
/// of a stranger could make the program ask for more memory than there is.
const MAX_PART_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Most bytes deflate can expand one byte into; a 3MF package stores or deflates its parts.
const MAX_DEFLATE_RATIO: u64 = 1032;

/// Why a package could not be read.
pub(crate) enum Fault {
    /// Its parts are encrypted.
    Protected,
    /// What is wrong with it.
    Bad(String),
}

impl From<String> for Fault {
    fn from(reason: String) -> Self {
        Fault::Bad(reason)
    }
}

/// A zip archive whose entries are read by name into memory, never to disk.
pub(crate) struct Package<R: Read + Seek> {
    archive: ZipArchive<BufReader<R>>,
}

impl<R: Read + Seek> Package<R> {
    /// Opens the archive, refusing one claiming a part larger than `MAX_PART_BYTES` or than
    /// `file_bytes` could inflate to, before any part is read, and one with an encrypted entry.
    pub(crate) fn open(source: R, file_bytes: u64) -> Result<Self, Fault> {
        let most = MAX_PART_BYTES.min(file_bytes.saturating_mul(MAX_DEFLATE_RATIO));
        let mut archive =
            ZipArchive::new(BufReader::new(source)).map_err(|error| error.to_string())?;
        for index in 0..archive.len() {
            let entry = archive
                .by_index_raw(index)
                .map_err(|error| error.to_string())?;
            if entry.encrypted() {
                return Err(Fault::Protected);
            }
            if entry.size() > most {
                return Err(Fault::Bad(format!(
                    "the part {} claims {} bytes",
                    String::from_utf8_lossy(entry.name_raw()),
                    entry.size()
                )));
            }
        }
        Ok(Self { archive })
    }

    /// The names of the entries.
    pub(crate) fn names(&self) -> impl Iterator<Item = Cow<'_, str>> {
        self.archive.file_names_raw().map(String::from_utf8_lossy)
    }

    /// The name of the first entry that ends with `ending`, in any case.
    pub(crate) fn ending(&self, ending: &str) -> Option<String> {
        self.names()
            .find(|name| name.to_ascii_lowercase().ends_with(ending))
            .map(Cow::into_owned)
    }

    /// A reader of the entry `name`.
    pub(crate) fn entry(&mut self, name: &str) -> Result<impl Read, String> {
        let index = self
            .index(name)
            .ok_or_else(|| format!("no part at {name}"))?;
        self.archive
            .by_index(index)
            .map_err(|error| format!("{name}: {error}"))
    }

    /// The bytes of the part `name`, or `None` when the package has no such part.
    pub(crate) fn bytes(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        if self.index(name).is_none() {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        self.entry(name)?
            .read_to_end(&mut bytes)
            .map_err(|error| format!("{name}: {error}"))?;
        Ok(Some(bytes))
    }

    /// The entry holding part `name`, as written or with its percent-escapes decoded; part names
    /// compare case-insensitively, zip entry names exactly.
    fn index(&self, name: &str) -> Option<usize> {
        let name = name.trim_start_matches('/');
        [Some(name.to_owned()), unescaped(name)]
            .into_iter()
            .flatten()
            .find_map(|name| {
                self.archive.index_for_name(&name).or_else(|| {
                    self.archive
                        .file_names_raw()
                        .position(|entry| entry.eq_ignore_ascii_case(name.as_bytes()))
                })
            })
    }
}

/// `name` with its percent-escapes decoded, when it has any and they decode to UTF-8.
fn unescaped(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    if !bytes.contains(&b'%') {
        return None;
    }
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        if let Some(byte) = escaped {
            decoded.push(byte);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(decoded).ok()
}
