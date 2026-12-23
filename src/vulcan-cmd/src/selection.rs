// SPDX-License-Identifier: GPL-3.0-only
//! The selection: the objects of the project the user has picked to act on.
//!
//! The session holds the one selection, so every view shows and changes the same one, and a
//! command's enabled test can read it.

use vulcan_graph::ObjectId;

/// An ordered list of distinct objects. The last one is the primary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// The selected objects, each once, in the order they were selected.
    ids: Vec<ObjectId>,
}

impl Selection {
    /// A selection of nothing.
    pub fn new() -> Selection {
        Selection::default()
    }

    /// A selection of `ids` in the order given. An id given more than once keeps its first
    /// place.
    pub fn from_ids(ids: impl IntoIterator<Item = ObjectId>) -> Selection {
        let mut selection = Selection::new();
        for id in ids {
            if !selection.contains(id) {
                selection.ids.push(id);
            }
        }
        selection
    }

    /// The selected objects, in the order they were selected.
    pub fn ids(&self) -> &[ObjectId] {
        &self.ids
    }

    /// Whether `id` is selected.
    pub fn contains(&self, id: ObjectId) -> bool {
        self.ids.contains(&id)
    }

    /// The number of selected objects.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The object selected last, which single-object actions use.
    pub fn primary(&self) -> Option<ObjectId> {
        self.ids.last().copied()
    }

    /// Drops every id for which `keep` is false, keeping the order of the rest.
    pub(crate) fn retain(&mut self, keep: impl Fn(ObjectId) -> bool) {
        self.ids.retain(|id| keep(*id));
    }
}
