// SPDX-License-Identifier: GPL-3.0-only
//! The document: its objects by id.
//!
//! A document has no public mutating method. Every change goes through a `Transaction` or a
//! crate-private constructor, so every edit is recorded in the undo history.

use std::collections::{BTreeMap, HashSet};

use crate::{KindId, Object, ObjectId, ParamName, ParamValues, Value};

/// The objects of one project.
#[derive(Debug, Clone)]
pub struct Document {
    /// The objects by id.
    objects: BTreeMap<ObjectId, Object>,
    /// The id the next inserted object gets. It never moves back, so an id is never reused.
    next_id: ObjectId,
    /// The number of insert, set and remove operations applied so far, undo and redo included.
    /// It is not part of the content.
    revision: u64,
}

impl Default for Document {
    fn default() -> Document {
        Document {
            objects: BTreeMap::new(),
            next_id: ObjectId::FIRST,
            revision: 0,
        }
    }
}

impl Document {
    /// An empty document.
    pub fn new() -> Document {
        Document::default()
    }

    /// The object with the id `id`, if the document holds it.
    pub fn object(&self, id: ObjectId) -> Option<&Object> {
        self.objects.get(&id)
    }

    /// Every object, in ascending id order.
    pub fn objects(&self) -> impl Iterator<Item = &Object> {
        self.objects.values()
    }

    /// Every object of the kind `kind`, in ascending id order.
    pub fn objects_of_kind<'a>(
        &'a self,
        kind: &'a KindId,
    ) -> impl Iterator<Item = &'a Object> + 'a {
        self.objects.values().filter(move |o| o.kind() == kind)
    }

    /// The number of objects.
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    /// Whether the document holds no object.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// The meshes the objects' values name.
    pub fn meshes(&self) -> HashSet<blake3::Hash> {
        let mut meshes = HashSet::new();
        for object in self.objects.values() {
            object.add_meshes(&mut meshes);
        }
        meshes
    }

    /// Adds an object with a given id, without checking it against a catalog and without a
    /// history entry. A loader uses it for a record of a kind no catalog entry describes. An id
    /// that is taken changes nothing.
    pub fn insert_unknown(&mut self, id: ObjectId, kind: KindId, values: ParamValues) {
        if self.insert_object(Object::new(id, kind, values)) {
            self.next_id = self.next_id.max(id.next().unwrap_or(id));
        }
    }

    /// The number of insert, set and remove operations applied to this document.
    ///
    /// It starts at 0 for a new or a loaded document and grows by 1 for every applied operation,
    /// undo, redo and gesture cancellation included. An edit that fails leaves it as it was. It is
    /// not part of `content()`, and a clone keeps it. A caller that caches something built from
    /// the document rebuilds it when the revision differs from the one it built from.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// What the document holds, for comparison: its objects.
    pub fn content(&self) -> DocumentContent<'_> {
        DocumentContent {
            objects: &self.objects,
        }
    }

    /// The id the next inserted object gets.
    pub(crate) fn next_id(&self) -> ObjectId {
        self.next_id
    }

    /// Sets the id the next inserted object gets to the one a stored document recorded.
    pub(crate) fn restore_next_id(&mut self, id: ObjectId) {
        self.next_id = id;
    }

    /// Sets the revision back to `revision`, after a set of operations was applied and reverted or
    /// a stored document was read.
    pub(crate) fn restore_revision(&mut self, revision: u64) {
        self.revision = revision;
    }

    /// Hands out the next id, or `None` when the ids are used up.
    pub(crate) fn allocate_id(&mut self) -> Option<ObjectId> {
        let id = self.next_id;
        self.next_id = id.next()?;
        Some(id)
    }

    /// Adds `object`. Returns false and changes nothing when its id is taken.
    pub(crate) fn insert_object(&mut self, object: Object) -> bool {
        if self.objects.contains_key(&object.id()) {
            return false;
        }
        self.objects.insert(object.id(), object);
        self.revision += 1;
        true
    }

    /// Removes the object equal to `object`. Returns false and changes nothing when the document
    /// holds no object with that id or holds a different one.
    pub(crate) fn remove_object(&mut self, object: &Object) -> bool {
        if self.objects.get(&object.id()) != Some(object) {
            return false;
        }
        self.objects.remove(&object.id());
        self.revision += 1;
        true
    }

    /// Replaces the value `from` of the parameter `name` of the object `id` with `to`. Returns
    /// false and changes nothing when the object is missing or its value is not `from`.
    pub(crate) fn swap_value(
        &mut self,
        id: ObjectId,
        name: &ParamName,
        from: &Value,
        to: &Value,
    ) -> bool {
        let Some(object) = self.objects.get_mut(&id) else {
            return false;
        };
        if object.value(name) != Some(from) {
            return false;
        }
        object.replace_value(name, to.clone());
        self.revision += 1;
        true
    }
}

/// A view of a document that compares its objects, and not its id counter.
///
/// Two documents with the same content can differ in the next id they hand out: undoing an insert
/// removes the object and keeps the counter.
#[derive(Debug, PartialEq)]
pub struct DocumentContent<'a> {
    /// The objects by id.
    objects: &'a BTreeMap<ObjectId, Object>,
}
