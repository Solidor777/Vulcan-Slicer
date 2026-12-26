// SPDX-License-Identifier: AGPL-3.0-only
//! The results held in memory, up to a limit, least recently used dropped first.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use glam::DAffine3;
use vulcan_geom::skin::Skin;
use vulcan_geom::{Mesh, MeshHash};

use super::key::Key;
use crate::step::PlaceFound;
use crate::{Bodies, BodyRole, Message, Supports};

/// A body of a stored result, its mesh by hash.
#[derive(Debug, Clone)]
pub(super) struct StoredBody {
    pub(super) hash: MeshHash,
    pub(super) placement: DAffine3,
    pub(super) role: BodyRole,
    pub(super) skin: Option<Arc<Skin>>,
}

/// One result. A dropped one keeps everything but its meshes, which are read back by hash.
#[derive(Debug, Clone)]
pub(super) struct Stored {
    /// The bodies, while they are in memory.
    pub(super) held: Option<Arc<Bodies>>,
    pub(super) frame: DAffine3,
    /// Each of the bodies.
    pub(super) parts: Vec<StoredBody>,
    /// Each of the spare pieces.
    pub(super) spare: Vec<StoredBody>,
    /// The description of the supports, which stays when the meshes are dropped.
    pub(super) supports: Option<Supports>,
    pub(super) facts: String,
    pub(super) warnings: Vec<Message>,
    pub(super) places: Vec<PlaceFound>,
    pub(super) time: Option<Duration>,
    /// When it was last used, on the store's own count.
    used: u64,
}

impl Stored {
    /// A result that is not in memory.
    pub(super) fn dropped(
        frame: DAffine3,
        parts: Vec<StoredBody>,
        spare: Vec<StoredBody>,
    ) -> Stored {
        Stored {
            held: None,
            frame,
            parts,
            spare,
            supports: None,
            facts: String::new(),
            warnings: Vec::new(),
            places: Vec::new(),
            time: None,
            used: 0,
        }
    }
}

/// The results by key.
pub(super) struct Store {
    entries: HashMap<Key, Stored>,
    limit_bytes: u64,
    clock: u64,
}

impl Store {
    pub(super) fn new(limit_bytes: u64) -> Store {
        Store {
            entries: HashMap::new(),
            limit_bytes,
            clock: 0,
        }
    }

    pub(super) fn get(&self, key: &Key) -> Option<&Stored> {
        self.entries.get(key)
    }

    pub(super) fn insert(&mut self, key: Key, stored: Stored) {
        self.entries.insert(key, stored);
        self.touch(&key);
    }

    pub(super) fn remove(&mut self, key: &Key) {
        self.entries.remove(key);
    }

    /// Marks the result as just used.
    pub(super) fn touch(&mut self, key: &Key) {
        if let Some(entry) = self.entries.get_mut(key) {
            self.clock += 1;
            entry.used = self.clock;
        }
    }

    /// Drops results other than the `pinned` ones until the meshes held fit the limit, a shared
    /// mesh counted once. Returns the meshes nothing here holds any more, to be written.
    pub(super) fn trim(&mut self, pinned: &HashSet<Key>) -> Vec<(MeshHash, Arc<Mesh>)> {
        let mut holders: HashMap<*const Mesh, usize> = HashMap::new();
        let mut total = 0;
        for bodies in self
            .entries
            .values()
            .filter_map(|entry| entry.held.as_ref())
        {
            for body in bodies.bodies.iter().chain(&bodies.spare) {
                let count = holders.entry(Arc::as_ptr(&body.mesh)).or_default();
                if *count == 0 {
                    total += body.mesh.bytes();
                }
                *count += 1;
            }
        }
        let mut freed = Vec::new();
        if total <= self.limit_bytes {
            return freed;
        }
        let mut oldest: Vec<(u64, Key)> = self
            .entries
            .iter()
            .filter(|(key, entry)| entry.held.is_some() && !pinned.contains(*key))
            .map(|(key, entry)| (entry.used, *key))
            .collect();
        oldest.sort_unstable_by_key(|&(used, _)| used);
        for (_, key) in oldest {
            if total <= self.limit_bytes {
                break;
            }
            let Some(entry) = self.entries.get_mut(&key) else {
                continue;
            };
            let Some(bodies) = entry.held.take() else {
                continue;
            };
            let held = bodies.bodies.iter().chain(&bodies.spare);
            for (body, part) in held.zip(entry.parts.iter().chain(&entry.spare)) {
                if let Some(count) = holders.get_mut(&Arc::as_ptr(&body.mesh)) {
                    *count -= 1;
                    if *count == 0 {
                        total -= body.mesh.bytes();
                        freed.push((part.hash, Arc::clone(&body.mesh)));
                    }
                }
            }
        }
        freed
    }
}
