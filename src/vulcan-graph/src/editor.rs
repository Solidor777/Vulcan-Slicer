// SPDX-License-Identifier: GPL-3.0-only
//! The editor: the one way to change a document.
//!
//! An edit runs a closure against a `Transaction`. Each operation is applied at once and recorded;
//! a failing closure is rolled back, and a successful one becomes a history entry. Because the
//! transaction records exactly what it applies, going through the history restores the document
//! exactly.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::history::{Op, undo_all};
use crate::{
    Catalog, Document, EntryId, GestureId, History, KindId, Message, Object, ObjectId, ParamDef,
    ParamName, ParamType, ParamValues, SchemaError, Value,
};

#[cfg(test)]
mod tests;

/// Why an edit, an undo or a redo cannot be done.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EditError {
    /// The catalog does not define the kind.
    #[error("kind `{0}` is not defined")]
    UnknownKind(KindId),
    /// The document holds no object with the id.
    #[error("object {0} is not in the document")]
    UnknownObject(ObjectId),
    /// A value does not fit the kind's schema.
    #[error("a value does not fit kind `{kind}`: {error}")]
    Schema {
        /// The kind whose schema refused the value.
        kind: KindId,
        /// What the schema refused.
        error: SchemaError,
    },
    /// A reference points at a missing object or at an object of a kind the parameter does not
    /// allow.
    #[error("parameter `{name}` cannot refer to object {target}")]
    RefTarget {
        /// The parameter holding the reference.
        name: ParamName,
        /// The first target that is missing or of a kind not allowed.
        target: ObjectId,
    },
    /// The history holds no entry with the id.
    #[error("that step is not in the history")]
    UnknownEntry(EntryId),
    /// A history entry does not fit the document. Nothing changes.
    #[error("the undo history does not match the document")]
    HistoryMismatch,
    /// The document has handed out every object id.
    #[error("the document has no object id left")]
    IdsExhausted,
}

/// A document, its undo history and the catalog its values are checked against.
#[derive(Debug, Clone)]
pub struct Editor {
    /// The document being edited.
    document: Document,
    /// The edits that led to `document`.
    history: History,
    /// The kinds the document may hold.
    catalog: Arc<Catalog>,
    /// The gesture of the edit recorded most recently, while nothing closes it. An edit with the
    /// same gesture merges into the current entry.
    open_gesture: Option<GestureId>,
    /// The entry of the saved state (`Some(None)` is the start of the project), or `None` when
    /// no state counts as saved.
    saved: Option<Option<EntryId>>,
}

impl Editor {
    /// An editor over an empty document.
    pub fn new(catalog: Arc<Catalog>) -> Editor {
        Editor::from_parts(Document::new(), History::default(), catalog)
    }

    /// An editor over a loaded document and its history. The loaded state counts as saved.
    pub fn from_parts(document: Document, history: History, catalog: Arc<Catalog>) -> Editor {
        let saved = Some(history.current());
        Editor {
            document,
            history,
            catalog,
            open_gesture: None,
            saved,
        }
    }

    /// The document.
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// The gesture the next edit merges into when it carries the same gesture: the gesture of the
    /// edit recorded most recently, until the editor moves through or clears the history.
    pub fn open_gesture(&self) -> Option<GestureId> {
        self.open_gesture
    }

    /// The history.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// The catalog the document's values are checked against.
    pub fn catalog(&self) -> &Arc<Catalog> {
        &self.catalog
    }

    /// Runs `f` as one recorded edit and returns its result.
    ///
    /// When `f` fails, everything it did is rolled back and nothing is recorded. When it succeeds
    /// and changed something, the edit becomes a history entry labelled `label`. An edit whose
    /// `gesture` equals that of the edit recorded just before it joins that edit's entry and
    /// keeps that entry's label.
    pub fn edit<R, E>(
        &mut self,
        label: &Message,
        gesture: Option<GestureId>,
        f: impl FnOnce(&mut Transaction<'_>) -> Result<R, E>,
    ) -> Result<R, E> {
        let revision = self.document.revision();
        let mut transaction = Transaction {
            document: &mut self.document,
            catalog: &self.catalog,
            ops: Vec::new(),
        };
        let result = f(&mut transaction);
        let Transaction { document, ops, .. } = transaction;
        match result {
            Ok(value) => {
                if !ops.is_empty() {
                    let merge = gesture.is_some() && gesture == self.open_gesture;
                    if merge && self.saved == Some(self.history.current()) {
                        // The merge overwrites the saved state.
                        self.saved = None;
                    }
                    self.history.record(label, ops, merge);
                    self.open_gesture = gesture;
                }
                Ok(value)
            }
            Err(error) => {
                let rolled_back = undo_all(&ops, document);
                debug_assert!(rolled_back, "operations just applied revert cleanly");
                document.restore_revision(revision);
                Err(error)
            }
        }
    }

    /// Goes back one entry. Returns whether there is one to revert.
    pub fn undo(&mut self) -> Result<bool, EditError> {
        self.open_gesture = None;
        let Some(current) = self.history.current() else {
            return Ok(false);
        };
        let parent = self.history.entry(current).and_then(|entry| entry.parent());
        self.history.jump(parent, &mut self.document)?;
        Ok(true)
    }

    /// Reverts the current entry and drops it from the history, when it was recorded under
    /// `gesture`. Returns whether it did. When the newest edit was made under another gesture, or
    /// none, or the editor moved through the history after it, nothing changes and the result is
    /// false.
    pub fn cancel_gesture(&mut self, gesture: GestureId) -> Result<bool, EditError> {
        if self.open_gesture != Some(gesture) {
            return Ok(false);
        }
        self.open_gesture = None;
        let cancelled = self.history.current();
        let dropped = self.history.discard(&mut self.document)?;
        if self.saved == Some(cancelled) {
            self.saved = None;
        }
        Ok(dropped)
    }

    /// Goes forward to the child used last. Returns whether there is one.
    pub fn redo(&mut self) -> Result<bool, EditError> {
        self.open_gesture = None;
        let Some(next) = self.history.next() else {
            return Ok(false);
        };
        self.history.jump(Some(next), &mut self.document)?;
        Ok(true)
    }

    /// Goes to the state of the entry `to`, or with `None` to the start of the project.
    pub fn jump(&mut self, to: Option<EntryId>) -> Result<(), EditError> {
        self.open_gesture = None;
        self.history.jump(to, &mut self.document)
    }

    /// Drops every history entry. The document stays as it is.
    pub fn clear_history(&mut self) {
        let modified = self.is_modified();
        self.open_gesture = None;
        self.history.clear();
        self.saved = (!modified).then_some(None);
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        self.history.undo_len() > 0
    }

    /// Whether there is a step to redo.
    pub fn can_redo(&self) -> bool {
        self.history.redo_len() > 0
    }

    /// Marks the current state as the saved one.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.history.current());
    }

    /// Marks every state as differing from the saved one, as when the file on disk is gone.
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    /// Whether the current state differs from the saved one.
    pub fn is_modified(&self) -> bool {
        self.saved != Some(self.history.current())
    }
}

/// The handle an edit closure changes the document through.
///
/// Each method checks its input against the catalog, applies the operation at once and records
/// it, so later steps of the same edit see the result.
#[derive(Debug)]
pub struct Transaction<'a> {
    /// The document being edited.
    document: &'a mut Document,
    /// The kinds the document may hold.
    catalog: &'a Catalog,
    /// The operations applied so far, in order.
    ops: Vec<Op>,
}

impl Transaction<'_> {
    /// The document as the edit has left it so far.
    pub fn document(&self) -> &Document {
        self.document
    }

    /// A copy of the document as it was when the transaction began.
    ///
    /// The copy is the current document with this transaction's recorded operations reverted,
    /// newest first.
    pub fn before(&self) -> Document {
        let mut document = self.document.clone();
        let reverted = undo_all(&self.ops, &mut document);
        debug_assert!(reverted, "recorded operations revert cleanly");
        document
    }

    /// Ids this transaction inserted, set or removed, ascending, each once.
    pub fn touched(&self) -> Vec<ObjectId> {
        let ids: BTreeSet<ObjectId> = self
            .ops
            .iter()
            .map(|op| match op {
                Op::Insert(object) | Op::Remove(object) => object.id(),
                Op::Set { id, .. } => *id,
            })
            .collect();
        ids.into_iter().collect()
    }

    /// The catalog the edit's values are checked against.
    pub fn catalog(&self) -> &Catalog {
        self.catalog
    }

    /// Adds an object of the kind `kind` and returns its id.
    ///
    /// `values` holds the parameters to set; the rest take their defaults.
    pub fn insert(&mut self, kind: &KindId, values: ParamValues) -> Result<ObjectId, EditError> {
        let schema = self
            .catalog
            .kind(kind)
            .ok_or_else(|| EditError::UnknownKind(kind.clone()))?;
        let resolved = schema
            .params
            .resolve(&values)
            .map_err(|error| EditError::Schema {
                kind: kind.clone(),
                error,
            })?;
        for def in schema.params.defs() {
            if let Some(value) = resolved.get(&def.name) {
                self.check_targets(def, value)?;
            }
        }
        let id = self.document.allocate_id().ok_or(EditError::IdsExhausted)?;
        self.apply(Op::Insert(Object::new(id, kind.clone(), resolved)));
        Ok(id)
    }

    /// Stores `value` as the parameter `name` of the object `id`.
    ///
    /// Storing the value the object already holds records nothing.
    pub fn set(&mut self, id: ObjectId, name: &ParamName, value: Value) -> Result<(), EditError> {
        let object = self
            .document
            .object(id)
            .ok_or(EditError::UnknownObject(id))?;
        let kind = object.kind();
        let schema = self
            .catalog
            .kind(kind)
            .ok_or_else(|| EditError::UnknownKind(kind.clone()))?;
        let refused = |error| EditError::Schema {
            kind: kind.clone(),
            error,
        };
        let def = schema
            .params
            .get(name)
            .ok_or_else(|| refused(SchemaError::UnknownParam { name: name.clone() }))?;
        def.check(&value).map_err(refused)?;
        self.check_targets(def, &value)?;
        let old = object
            .value(name)
            .ok_or_else(|| refused(SchemaError::MissingParam { name: name.clone() }))?;
        if *old == value {
            return Ok(());
        }
        let op = Op::Set {
            id,
            name: name.clone(),
            old: old.clone(),
            new: value,
        };
        self.apply(op);
        Ok(())
    }

    /// Removes the object `id` and returns it.
    ///
    /// References that other objects hold to it are left as they are.
    pub fn remove(&mut self, id: ObjectId) -> Result<Object, EditError> {
        let object = self
            .document
            .object(id)
            .ok_or(EditError::UnknownObject(id))?
            .clone();
        self.apply(Op::Remove(object.clone()));
        Ok(object)
    }

    /// Applies `op` to the document and records it. The caller builds `op` from the document's
    /// current state, so it fits.
    fn apply(&mut self, op: Op) {
        let applied = op.redo(self.document);
        debug_assert!(applied, "an operation built from the current state applies");
        self.ops.push(op);
    }

    /// Checks that every object `value` refers to exists and has a kind `def` allows.
    fn check_targets(&self, def: &ParamDef, value: &Value) -> Result<(), EditError> {
        let kinds: &[KindId] = match &def.ty {
            ParamType::Ref { kinds, .. } | ParamType::RefList { kinds } => kinds,
            _ => &[],
        };
        let targets: &[ObjectId] = match value {
            Value::Ref(Some(target)) => std::slice::from_ref(target),
            Value::RefList(targets) => targets,
            _ => &[],
        };
        let allowed = |target: &ObjectId| {
            self.document
                .object(*target)
                .is_some_and(|object| kinds.is_empty() || kinds.contains(object.kind()))
        };
        match targets.iter().find(|target| !allowed(target)) {
            Some(&target) => Err(EditError::RefTarget {
                name: def.name.clone(),
                target,
            }),
            None => Ok(()),
        }
    }
}
