// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The answers to clearance tests already given about one model.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard};

use crate::clear::Beam;
use crate::pad::PadKey;
use crate::tree::PAD_SECTORS;

/// How many locks the answers are split over, so the threads of one growth seldom wait on
/// each other; a power of two.
const SHARDS: usize = 16;

/// The most answers one shard keeps before it forgets them all: 16 shards of this hold
/// nearly half a million beams, about 20 MB, more than a dense model's forest asks about.
const MAX_ANSWERS_PER_SHARD: usize = held_by(1 << 15);

/// The same for whether a pad stands clear: a column tries up to 25, so 16 shards of this
/// hold a dense plate's, about 4 MB.
const MAX_PADS_PER_SHARD: usize = held_by(1 << 13);

/// The same for a pad's reach round it, asked only of a pad that fits nowhere whole: about 3 MB.
const MAX_ROOMS_PER_SHARD: usize = held_by(1 << 11);

/// How many entries a map of `slots` slots holds before it doubles: 7/8 of them.
const fn held_by(slots: usize) -> usize {
    slots / 8 * 7
}

/// Whether a beam clears a part of the model and how much room a pad has beside it, as already
/// answered, so that a question asked again is not worked out again. Kept under the part's index,
/// the walls beside the model under the one after the last part, so one value serves one
/// [`Placed`](crate::placed::Placed): walls need new ones.
#[derive(Debug, Default)]
pub struct Clearances {
    shards: [Mutex<Shard>; SHARDS],
}

#[derive(Debug, Default)]
struct Shard {
    answers: HashMap<(usize, [u32; 8]), bool>,
    pads_clear: HashMap<(usize, PadKey), bool>,
    pad_rooms: HashMap<(usize, PadKey), [f32; PAD_SECTORS]>,
}

impl Clearances {
    /// Whether `beam` clears part `part`, from what is kept, or by `sweep` once.
    pub(crate) fn answer(&self, part: usize, beam: &Beam, sweep: impl FnOnce() -> bool) -> bool {
        let key = key_of(beam);
        let slot = Slot::new(part, &key, MAX_ANSWERS_PER_SHARD);
        self.recall_or(slot, (part, key), |shard| &mut shard.answers, sweep)
    }

    /// Whether the pad under `key` keeps its clearance from part `part` all round.
    pub(crate) fn pad_clear(&self, part: usize, key: PadKey, look: impl FnOnce() -> bool) -> bool {
        let slot = Slot::new(part, &key, MAX_PADS_PER_SHARD);
        self.recall_or(slot, (part, key), |shard| &mut shard.pads_clear, look)
    }

    /// How far the pad under `key` reaches in each sector before part `part`.
    pub(crate) fn pad_room(
        &self,
        part: usize,
        key: PadKey,
        look: impl FnOnce() -> [f32; PAD_SECTORS],
    ) -> [f32; PAD_SECTORS] {
        let slot = Slot::new(part, &key, MAX_ROOMS_PER_SHARD);
        self.recall_or(slot, (part, key), |shard| &mut shard.pad_rooms, look)
    }

    /// The answer kept under `key` in the map `map` picks, or `work`'s, kept from then on.
    fn recall_or<K: Hash + Eq, V: Copy>(
        &self,
        slot: Slot,
        key: K,
        map: impl Fn(&mut Shard) -> &mut HashMap<K, V>,
        work: impl FnOnce() -> V,
    ) -> V {
        if let Some(answer) = map(&mut self.lock(slot.shard)).get(&key) {
            return *answer;
        }
        let answer = work();
        keep(map(&mut self.lock(slot.shard)), key, answer, slot.limit);
        answer
    }

    fn lock(&self, shard: usize) -> MutexGuard<'_, Shard> {
        self.shards[shard]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Puts `answer` under `key`, forgetting all `answers` first once they hold `limit`.
fn keep<K: Hash + Eq, V>(answers: &mut HashMap<K, V>, key: K, answer: V, limit: usize) {
    if answers.len() >= limit {
        answers.clear();
    }
    answers.insert(key, answer);
}

/// In which shard one answer is kept, and how many that shard's map holds.
struct Slot {
    shard: usize,
    limit: usize,
}

impl Slot {
    fn new(part: usize, key: &[u32], limit: usize) -> Slot {
        Slot {
            shard: (shard_of(key) + part) % SHARDS,
            limit,
        }
    }
}

fn key_of(beam: &Beam) -> [u32; 8] {
    [
        beam.from.x.to_bits(),
        beam.from.y.to_bits(),
        beam.from.z.to_bits(),
        beam.to.x.to_bits(),
        beam.to.y.to_bits(),
        beam.to.z.to_bits(),
        beam.from_radius_mm.to_bits(),
        beam.to_radius_mm.to_bits(),
    ]
}

/// Which shard `key` is kept in: its words mixed so neighbouring beams spread out.
fn shard_of(key: &[u32]) -> usize {
    let mixed = key.iter().fold(0_u32, |hash, word| {
        (hash.rotate_left(5) ^ word).wrapping_mul(0x9E37_79B9)
    });
    (mixed >> 28) as usize % SHARDS
}
