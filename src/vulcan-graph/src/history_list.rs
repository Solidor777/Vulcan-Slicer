// SPDX-License-Identifier: AGPL-3.0-only
//! The rows of the history list.
//!
//! The list shows one line through the history tree: from the start of the project to the current
//! entry and on along the entries redo would visit. Every other branch folds into one row below
//! the row it forks from.

use std::collections::{BTreeMap, BTreeSet};

use crate::{EntryId, History, Message};

#[cfg(test)]
mod tests;

/// One row of the history list.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoryRow {
    /// One state of the project.
    Entry {
        /// The entry, or `None` for the start of the project.
        id: Option<EntryId>,
        /// What the entry did.
        label: Message,
        /// When the entry was recorded, in milliseconds of Unix time. Zero for the start of the
        /// project, which has no recorded time.
        time_ms: u64,
        /// Where the entry stands relative to the current one.
        place: RowPlace,
    },
    /// The fold row of a branch off the shown line.
    SideBranch {
        /// The first entry of the branch.
        first: EntryId,
        /// The number of entries in the branch, those of its own branches included.
        count: usize,
        /// Whether the entries of the branch follow this row, oldest first.
        open: bool,
    },
}

/// Where an entry stands relative to the current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowPlace {
    /// Before the current entry.
    Past,
    /// The entry whose state the document is in.
    Current,
    /// After the current entry, where redo goes.
    Future,
    /// On a side branch.
    Side,
}

/// The rows of `history`, from the start of the project down. A side branch whose first entry is
/// in `open_branches` lists its entries.
pub fn history_rows(history: &History, open_branches: &BTreeSet<EntryId>) -> Vec<HistoryRow> {
    let parent_of = |id: EntryId| history.entry(id).and_then(|entry| entry.parent());
    let mut line: Vec<EntryId> =
        std::iter::successors(history.current(), |&id| parent_of(id)).collect();
    line.reverse();
    let past = line.len();
    line.extend(std::iter::successors(history.next(), |&id| {
        history.next_of(Some(id))
    }));

    let mut children: BTreeMap<Option<EntryId>, Vec<EntryId>> = BTreeMap::new();
    for entry in history.entries() {
        children.entry(entry.parent()).or_default().push(entry.id());
    }
    let entry_row = |id: EntryId, place: RowPlace| {
        history.entry(id).map(|entry| HistoryRow::Entry {
            id: Some(id),
            label: entry.label().clone(),
            time_ms: entry.time_ms(),
            place,
        })
    };

    let mut rows = Vec::new();
    rows.extend(
        Message::parse("graph.history_start")
            .ok()
            .map(|label| HistoryRow::Entry {
                id: None,
                label,
                time_ms: 0,
                place: if history.current().is_none() {
                    RowPlace::Current
                } else {
                    RowPlace::Past
                },
            }),
    );
    let forks = std::iter::once(None).chain(line.iter().copied().map(Some));
    for (index, fork) in forks.enumerate() {
        let next = line.get(index).copied();
        let sides = children.get(&fork).into_iter().flatten().copied();
        for first in sides.filter(|&child| Some(child) != next) {
            let mut branch = BTreeSet::from([first]);
            let mut waiting = vec![first];
            while let Some(id) = waiting.pop() {
                for &child in children.get(&Some(id)).into_iter().flatten() {
                    branch.insert(child);
                    waiting.push(child);
                }
            }
            let open = open_branches.contains(&first);
            rows.push(HistoryRow::SideBranch {
                first,
                count: branch.len(),
                open,
            });
            if open {
                rows.extend(
                    branch
                        .into_iter()
                        .filter_map(|id| entry_row(id, RowPlace::Side)),
                );
            }
        }
        let place = match (index + 1).cmp(&past) {
            std::cmp::Ordering::Less => RowPlace::Past,
            std::cmp::Ordering::Equal => RowPlace::Current,
            std::cmp::Ordering::Greater => RowPlace::Future,
        };
        rows.extend(next.and_then(|id| entry_row(id, place)));
    }
    rows
}
