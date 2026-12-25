// SPDX-License-Identifier: GPL-3.0-only
//! The edit history: a tree of recorded operations grouped into entries.
//!
//! Each entry stores the operations that lead from its parent's state to its own, with the value
//! each one replaces and the value it stores. Going back applies them backwards and going forward
//! forwards, and each operation first checks that the document is in the state it expects, so a
//! history that does not fit its document is refused and cannot corrupt it. An edit made after
//! going back starts a branch; no entry is dropped.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Document, EditError, Message, Object, ObjectId, ParamName, Value};

/// Marks edits that belong to one continuous user action, such as one drag.
///
/// Edits made with the same gesture, with nothing recorded between them, form one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GestureId(u64);

impl GestureId {
    /// A gesture id that no other call in this process returns.
    pub fn fresh() -> GestureId {
        /// The number the next gesture gets.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        GestureId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// One recorded operation on a document.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Op {
    /// Adds the object.
    Insert(Object),
    /// Removes the object.
    Remove(Object),
    /// Replaces one value of an object.
    Set {
        /// The object the value belongs to.
        id: ObjectId,
        /// The parameter the value belongs to.
        name: ParamName,
        /// The value the operation replaces.
        old: Value,
        /// The value the operation stores.
        new: Value,
    },
}

impl Op {
    /// Applies the operation. Returns false and leaves the document alone when the document is
    /// not in the state the operation starts from.
    pub(crate) fn redo(&self, document: &mut Document) -> bool {
        match self {
            Op::Insert(object) => document.insert_object(object.clone()),
            Op::Remove(object) => document.remove_object(object),
            Op::Set { id, name, old, new } => document.swap_value(*id, name, old, new),
        }
    }

    /// Reverts the operation. Returns false and leaves the document alone when the document is
    /// not in the state the operation produces.
    pub(crate) fn undo(&self, document: &mut Document) -> bool {
        match self {
            Op::Insert(object) => document.remove_object(object),
            Op::Remove(object) => document.insert_object(object.clone()),
            Op::Set { id, name, old, new } => document.swap_value(*id, name, new, old),
        }
    }

    /// Adds the meshes the operation's values name to `into`.
    fn add_meshes(&self, into: &mut HashSet<blake3::Hash>) {
        match self {
            Op::Insert(object) | Op::Remove(object) => object.add_meshes(into),
            Op::Set { old, new, .. } => {
                old.add_meshes(into);
                new.add_meshes(into);
            }
        }
    }
}

/// Reverts `ops` from last to first. Returns false at the first one that does not fit, leaving the
/// later ones reverted.
pub(crate) fn undo_all(ops: &[Op], document: &mut Document) -> bool {
    ops.iter().rev().all(|op| op.undo(document))
}

/// The number of one history entry. A history never gives two entries the same number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryId(u64);

impl EntryId {
    /// The id with the number `raw`, or `None` for zero.
    pub fn from_raw(raw: u64) -> Option<EntryId> {
        (raw != 0).then_some(EntryId(raw))
    }

    /// The id's number.
    pub fn raw(self) -> u64 {
        self.0
    }
}

/// One entry of the history: a label and the operations that lead to it from its parent.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The entry's number.
    pub(crate) id: EntryId,
    /// The entry this one follows, or `None` for the start of the project.
    pub(crate) parent: Option<EntryId>,
    /// When the entry was recorded, in milliseconds of Unix time.
    pub(crate) time_ms: u64,
    /// The label of the first edit of the entry. It is stored and never rendered here.
    pub(crate) label: Message,
    /// The operations, in application order.
    pub(crate) ops: Vec<Op>,
    /// The child used last.
    pub(crate) next: Option<EntryId>,
    /// The parent's child used last before this entry was recorded.
    pub(crate) replaced_next: Option<EntryId>,
}

impl Entry {
    /// The entry's number.
    pub fn id(&self) -> EntryId {
        self.id
    }

    /// The entry this one follows, or `None` for the start of the project.
    pub fn parent(&self) -> Option<EntryId> {
        self.parent
    }

    /// When the entry was recorded, in milliseconds of Unix time.
    pub fn time_ms(&self) -> u64 {
        self.time_ms
    }

    /// The label of the first edit of the entry.
    pub fn label(&self) -> &Message {
        &self.label
    }

    /// The number of operations in the entry.
    #[cfg(test)]
    pub(crate) fn op_count(&self) -> usize {
        self.ops.len()
    }

    /// Adds the operations of a further edit of the same gesture.
    ///
    /// A set of a parameter the entry already sets replaces that operation's stored value, so the
    /// first replaced value is kept and a long drag stays one operation per parameter. A set on an
    /// object the entry inserts updates the inserted object.
    fn merge(&mut self, ops: Vec<Op>) {
        for op in ops {
            let Op::Set { id, name, old, new } = op else {
                self.ops.push(op);
                continue;
            };
            let target = self.ops.iter_mut().rev().find(|recorded| match recorded {
                Op::Set {
                    id: set_id,
                    name: set_name,
                    ..
                } => *set_id == id && *set_name == name,
                Op::Insert(object) => object.id() == id,
                Op::Remove(_) => false,
            });
            match target {
                Some(Op::Set { new: stored, .. }) => *stored = new,
                Some(Op::Insert(object)) => {
                    object.replace_value(&name, new);
                }
                _ => self.ops.push(Op::Set { id, name, old, new }),
            }
        }
    }
}

/// Every edit of one document, as a tree that starts at the start of the project.
#[derive(Debug, Clone, Default)]
pub struct History {
    /// The entries by number, so in the order they were recorded.
    pub(crate) entries: BTreeMap<EntryId, Entry>,
    /// The entry whose state the document is in, or `None` at the start of the project.
    pub(crate) current: Option<EntryId>,
    /// The child of the start of the project used last.
    pub(crate) first: Option<EntryId>,
    /// The number of entries ever recorded.
    pub(crate) recorded: u64,
}

impl History {
    /// The entry with the number `id`.
    pub fn entry(&self, id: EntryId) -> Option<&Entry> {
        self.entries.get(&id)
    }

    /// Every entry, oldest first.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    /// The entry whose state the document is in, or `None` at the start of the project.
    pub fn current(&self) -> Option<EntryId> {
        self.current
    }

    /// The entry redo would go to: the child of the current one that was used last.
    pub fn next(&self) -> Option<EntryId> {
        self.next_of(self.current)
    }

    /// The meshes that any entry names, so going to any state finds them.
    pub fn meshes(&self) -> HashSet<blake3::Hash> {
        let mut meshes = HashSet::new();
        for op in self.entries.values().flat_map(|entry| &entry.ops) {
            op.add_meshes(&mut meshes);
        }
        meshes
    }

    /// The number of steps that can be undone.
    pub fn undo_len(&self) -> usize {
        self.chain(self.current).count()
    }

    /// The number of steps that can be redone.
    pub fn redo_len(&self) -> usize {
        std::iter::successors(self.next(), |&id| self.next_of(Some(id))).count()
    }

    /// The label of the step undo would revert.
    pub fn undo_label(&self) -> Option<&Message> {
        self.current.and_then(|id| self.entry(id)).map(Entry::label)
    }

    /// The label of the step redo would apply.
    pub fn redo_label(&self) -> Option<&Message> {
        self.next().and_then(|id| self.entry(id)).map(Entry::label)
    }

    /// The child of `at` that was used last.
    pub(crate) fn next_of(&self, at: Option<EntryId>) -> Option<EntryId> {
        match at {
            Some(id) => self.entry(id).and_then(|entry| entry.next),
            None => self.first,
        }
    }

    /// Makes `child` the child of `parent` used last.
    fn set_next(&mut self, parent: Option<EntryId>, child: Option<EntryId>) {
        match parent {
            Some(id) => {
                if let Some(entry) = self.entries.get_mut(&id) {
                    entry.next = child;
                }
            }
            None => self.first = child,
        }
    }

    /// The entry `from` and its ancestors, nearest first.
    fn chain(&self, from: Option<EntryId>) -> impl Iterator<Item = &Entry> {
        std::iter::successors(from.and_then(|id| self.entry(id)), |entry| {
            entry.parent.and_then(|id| self.entry(id))
        })
    }

    /// Records applied operations as a new entry below the current one, or into the current entry
    /// when `merge` is set.
    pub(crate) fn record(&mut self, label: &Message, ops: Vec<Op>, merge: bool) {
        if merge && let Some(top) = self.current.and_then(|id| self.entries.get_mut(&id)) {
            top.merge(ops);
            return;
        }
        self.recorded += 1;
        let id = EntryId(self.recorded);
        let entry = Entry {
            id,
            parent: self.current,
            time_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| {
                    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
                }),
            label: label.clone(),
            ops,
            next: None,
            replaced_next: self.next(),
        };
        self.set_next(self.current, Some(id));
        self.entries.insert(id, entry);
        self.current = Some(id);
    }

    /// Brings `document` from the current entry's state to that of `to`: back to the nearest
    /// shared ancestor, then forward. `None` is the start of the project.
    ///
    /// An unknown entry, or a step of the walk that does not fit the document, is refused and
    /// changes nothing.
    pub(crate) fn jump(
        &mut self,
        to: Option<EntryId>,
        document: &mut Document,
    ) -> Result<(), EditError> {
        if let Some(id) = to
            && !self.entries.contains_key(&id)
        {
            return Err(EditError::UnknownEntry(id));
        }
        let here: HashSet<EntryId> = self.chain(self.current).map(Entry::id).collect();
        let forward: Vec<&Entry> = self
            .chain(to)
            .take_while(|entry| !here.contains(&entry.id))
            .collect();
        let shared = forward.last().map_or(to, |entry| entry.parent);
        let back: Vec<&Entry> = self
            .chain(self.current)
            .take_while(|entry| Some(entry.id) != shared)
            .collect();

        let mut scratch = document.clone();
        let fits = back.iter().all(|entry| undo_all(&entry.ops, &mut scratch))
            && forward
                .iter()
                .rev()
                .all(|entry| entry.ops.iter().all(|op| op.redo(&mut scratch)));
        if !fits {
            return Err(EditError::HistoryMismatch);
        }
        let used: Vec<(Option<EntryId>, EntryId)> = back
            .iter()
            .chain(&forward)
            .map(|entry| (entry.parent, entry.id))
            .collect();
        for (parent, child) in used {
            self.set_next(parent, Some(child));
        }
        *document = scratch;
        self.current = to;
        Ok(())
    }

    /// Reverts the current entry on `document` and drops it, so that it leaves no trace. The
    /// entry has no children. Returns whether there is one.
    pub(crate) fn discard(&mut self, document: &mut Document) -> Result<bool, EditError> {
        let Some(id) = self.current else {
            return Ok(false);
        };
        let Some(parent) = self.entry(id).map(Entry::parent) else {
            return Ok(false);
        };
        self.jump(parent, document)?;
        if let Some(entry) = self.entries.remove(&id) {
            self.set_next(parent, entry.replaced_next);
        }
        Ok(true)
    }

    /// Replaces each value that `change` gives another one for, in every entry. Returns whether
    /// there was one.
    pub(crate) fn rewrite(
        &mut self,
        change: &impl Fn(&ParamName, &Value) -> Option<Value>,
    ) -> bool {
        let mut changed = false;
        let mut apply = |name: &ParamName, value: &mut Value| {
            if let Some(new) = change(name, value) {
                *value = new;
                changed = true;
            }
        };
        for op in self.entries.values_mut().flat_map(|entry| &mut entry.ops) {
            match op {
                Op::Insert(object) | Op::Remove(object) => {
                    let mut values = object.values().clone();
                    for (name, value) in &mut values {
                        apply(name, value);
                        object.replace_value(name, value.clone());
                    }
                }
                Op::Set { name, old, new, .. } => {
                    apply(name, old);
                    apply(name, new);
                }
            }
        }
        changed
    }

    /// Drops every entry. Later entries keep counting from the last number.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.current = None;
        self.first = None;
    }
}
