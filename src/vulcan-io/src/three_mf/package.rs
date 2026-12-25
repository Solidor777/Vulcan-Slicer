// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! What a 3MF package's archive holds by the 3MF specifications: its relationships, the root
//! model part they name, and its model parts.

use std::io::{BufReader, Read, Seek};

use quick_xml::Reader;
use quick_xml::XmlVersion;
use quick_xml::events::Event;

use super::model::Model;
use super::parse::parse;
use crate::NotRead;
use crate::package::Package;

/// The relationship type naming the root model part, the package's `StartPart` (3MF Core Specification).
const START_PART: &str = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";

/// Where a package keeps its root model when its relationships do not say.
const USUAL_ROOT: &str = "3D/3dmodel.model";

/// How the type of the relationship naming a package's key store ends (3MF Secure Content
/// Specification): a package with one has encrypted parts.
const KEY_STORE: &str = "/keystore";

impl<R: Read + Seek> Package<R> {
    /// Whether the package's relationships name a key store.
    pub(super) fn protected(&mut self) -> Result<bool, String> {
        Ok(self
            .relationships()?
            .iter()
            .any(|(kind, _)| kind.ends_with(KEY_STORE)))
    }

    /// The root model part's name, as `_rels/.rels` gives it.
    pub(super) fn root_name(&mut self) -> Result<String, String> {
        Ok(self
            .relationships()?
            .into_iter()
            .find(|(kind, _)| kind == START_PART)
            .map_or_else(|| USUAL_ROOT.to_owned(), |(_, target)| target))
    }

    fn relationships(&mut self) -> Result<Vec<(String, String)>, String> {
        match self.bytes("_rels/.rels")? {
            Some(part) => relationships(&part),
            None => Ok(Vec::new()),
        }
    }

    /// The settings and supports that other slicers keep in entries of their own.
    pub(super) fn not_read(&self) -> Vec<NotRead> {
        self.names()
            .filter_map(|name| {
                let name = name.to_ascii_lowercase();
                let name = name.strip_prefix("metadata/")?;
                if name.ends_with(".config") {
                    Some(NotRead::OtherSettings)
                } else {
                    name.ends_with("support_points.txt")
                        .then_some(NotRead::Supports)
                }
            })
            .collect()
    }

    /// The model part `name` read whole; `root` as [`parse`] takes it.
    pub(super) fn model(&mut self, name: &str, root: bool) -> Result<Model, String> {
        let part = self.entry(name)?;
        parse(BufReader::new(part), root).map_err(|reason| format!("{name}: {reason}"))
    }
}

/// A part name the way the walk keys it: no leading slash, ASCII case folded.
pub(super) fn part_name(name: &str) -> String {
    name.trim_start_matches('/').to_ascii_lowercase()
}

/// The type and target of each relationship in a `.rels` part.
fn relationships(part: &[u8]) -> Result<Vec<(String, String)>, String> {
    let mut reader = Reader::from_reader(part);
    let mut buffer = Vec::new();
    let mut all = Vec::new();
    loop {
        match reader
            .read_event_into(&mut buffer)
            .map_err(|error| format!("/_rels/.rels: {error}"))?
        {
            Event::Start(element) | Event::Empty(element)
                if element.local_name().as_ref() == "Relationship" =>
            {
                let kind = element.try_get_attribute("Type").ok().flatten();
                let target = element.try_get_attribute("Target").ok().flatten();
                if let (Some(kind), Some(target)) = (kind, target) {
                    let target = target
                        .normalized_value(XmlVersion::Implicit1_0)
                        .map_err(|error| format!("/_rels/.rels: {error}"))?;
                    all.push((kind.value.into_owned(), target.into_owned()));
                }
            }
            Event::Eof => return Ok(all),
            _ => {}
        }
        buffer.clear();
    }
}
