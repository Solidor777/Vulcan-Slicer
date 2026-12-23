// SPDX-License-Identifier: GPL-3.0-only
//! Objects and their identity.
//!
//! Objects refer to each other by id and never by position, so an id stays valid when other
//! objects are inserted or removed.

use std::collections::HashSet;
use std::fmt;
use std::num::NonZeroU64;

use crate::{KindId, ParamName, ParamValues, Value};

/// The stable id of one object in a document. Zero is not an id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(NonZeroU64);

impl ObjectId {
    /// The id a new document hands out first.
    pub(crate) const FIRST: ObjectId = ObjectId(NonZeroU64::MIN);

    /// The id after this one, or `None` when this is the largest id.
    pub(crate) fn next(self) -> Option<ObjectId> {
        self.0.checked_add(1).map(ObjectId)
    }

    /// The id with the number `raw`, or `None` for zero.
    pub fn from_raw(raw: u64) -> Option<ObjectId> {
        NonZeroU64::new(raw).map(ObjectId)
    }

    /// The id's number.
    pub fn raw(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// One object of a document: an id, a kind and a value for every parameter of the kind.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    /// The object's id, unique in its document.
    id: ObjectId,
    /// The kind whose schema the values follow.
    kind: KindId,
    /// One value per parameter of the kind.
    values: ParamValues,
}

impl Object {
    /// An object with the given parts. The caller has resolved `values` through the kind's schema.
    pub(crate) fn new(id: ObjectId, kind: KindId, values: ParamValues) -> Object {
        Object { id, kind, values }
    }

    /// Adds the meshes the object's values name to `into`.
    pub(crate) fn add_meshes(&self, into: &mut HashSet<blake3::Hash>) {
        for value in self.values.values() {
            value.add_meshes(into);
        }
    }

    /// Stores `value` under `name` and returns the value it replaces.
    pub(crate) fn replace_value(&mut self, name: &ParamName, value: Value) -> Option<Value> {
        self.values.insert(name.clone(), value)
    }

    /// The object's id.
    pub fn id(&self) -> ObjectId {
        self.id
    }

    /// The object's kind.
    pub fn kind(&self) -> &KindId {
        &self.kind
    }

    /// Every value of the object, by parameter name.
    pub fn values(&self) -> &ParamValues {
        &self.values
    }

    /// The value of the parameter `name`, if the object's kind defines it.
    pub fn value(&self, name: &ParamName) -> Option<&Value> {
        self.values.get(name)
    }
}
