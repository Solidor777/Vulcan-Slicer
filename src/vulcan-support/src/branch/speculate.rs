// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Judging the merges waiting in the heap several at a time, each answer kept under its own pair,
//! so that the order of the heap alone says which wins.

use super::Forest;
use super::merge::Candidate;
use crate::placed::Placed;
use std::collections::{BinaryHeap, HashMap};
use vulcan_task::{Cancelled, TaskContext};

/// How many merges waiting in the heap are judged at once when one has to be: a smaller batch
/// leaves workers idle, a larger one judges more merges whose fronts die first.
const AHEAD: usize = 16;

/// Which merges have been judged, by their fronts and drop: a front never moves once made,
/// so the answer holds until the merge is taken or its fronts are gone.
pub(super) type Judged = HashMap<(usize, usize, u32), bool>;

impl Forest<'_> {
    /// Whether `candidate` [`Self::accepts`]: judged with the next merges waiting in `heap`, all
    /// at once, when it has not been yet. The answer is the one judging it alone gives.
    pub(super) fn accepted(
        &self,
        candidate: &Candidate,
        heap: &mut BinaryHeap<Candidate>,
        judged: &mut Judged,
        placed: &Placed<'_>,
        task: &TaskContext,
    ) -> Result<bool, Cancelled> {
        if let Some(answer) = judged.get(&key(candidate)) {
            return Ok(*answer);
        }
        let mut taken = Vec::with_capacity(AHEAD);
        let mut batch = vec![*candidate];
        while batch.len() < AHEAD
            && let Some(next) = heap.pop()
        {
            // A merge onto a carrier names the carrier as `b`, not a front.
            let live = || self.fronts[next.a].alive && self.fronts[next.b].alive;
            if !next.onto_carrier && live() && !judged.contains_key(&key(&next)) {
                batch.push(next);
            }
            taken.push(next);
        }
        let answers = task.map_chunks(&batch, 1, |_, one| self.accepts(&one[0], placed))?;
        for (merge, answer) in batch.iter().zip(answers) {
            judged.insert(key(merge), answer);
        }
        heap.extend(taken);
        Ok(judged[&key(candidate)])
    }
}

fn key(candidate: &Candidate) -> (usize, usize, u32) {
    (candidate.a, candidate.b, candidate.drop_mm.to_bits())
}
