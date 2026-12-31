// SPDX-License-Identifier: AGPL-3.0-only
//! What Copy and Cut hold for Paste: records kept as values, apart from the project.

use std::collections::BTreeMap;

use glam::DAffine3;
use vulcan_geom::Box3;
use vulcan_graph::{Object, ObjectId, Value, built_in_name as name};

use crate::Session;
use crate::objects::Cutters;

/// A chosen model or group of the clip.
#[derive(Debug, Clone)]
pub(crate) struct Piece {
    /// The id it had when it was copied.
    pub(crate) node: ObjectId,
    /// The box round its models then, in world millimetres; none without a shape.
    pub(crate) bounds: Option<Box3>,
    /// Whether it was held on a place of its parent. A paste that inserts it anew lets it go.
    pub(crate) attached: bool,
}

/// What Paste puts into the project.
#[derive(Debug, Clone)]
pub(crate) enum Clip {
    /// Models and groups.
    Models {
        /// The chosen ones.
        pieces: Vec<Piece>,
        /// Their records, those of everything that moves with them or cuts them, and of the
        /// steps and folds of all of these, as they were when copied.
        records: Vec<Object>,
        /// The frame each model and group among the records started at then.
        starts: BTreeMap<ObjectId, DAffine3>,
        /// How each cutter stood to the parts it cut then.
        cutters: Cutters,
    },
    /// Steps of one model.
    Steps(StepClip),
}

/// Steps as they were when copied.
#[derive(Debug, Clone)]
pub(crate) struct StepClip {
    /// The steps, in the order of their chain.
    pub(crate) steps: Vec<Object>,
    /// The folds they are in.
    pub(crate) folds: Vec<Object>,
}

impl Session {
    /// The names of what was copied or cut, one a line; none while nothing is.
    pub fn clip_text(&self) -> Option<String> {
        let (pieces, records) = match self.clip()? {
            Clip::Models {
                pieces, records, ..
            } => (pieces, records),
            Clip::Steps(copied) => return Some(self.step_names(&copied.steps)),
        };
        let named = |piece: &Piece| {
            let record = records.iter().find(|record| record.id() == piece.node)?;
            match record.value(&name("name"))? {
                Value::Text(text) => Some(text.as_str()),
                _ => None,
            }
        };
        Some(
            pieces
                .iter()
                .filter_map(named)
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    /// What each of `steps` is called, one a line: its own name, else that of its kind.
    fn step_names(&self, steps: &[Object]) -> String {
        let catalog = self.editor().catalog();
        steps
            .iter()
            .filter_map(|step| match step.value(&name("label")) {
                Some(Value::Text(label)) if !label.is_empty() => Some(label.as_str()),
                _ => catalog.kind(step.kind()).map(|kind| kind.label.as_str()),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
