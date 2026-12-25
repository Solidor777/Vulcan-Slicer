// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Which triangles of a mesh meet at which edges.

use vulcan_task::{Cancelled, TaskContext};

use super::PIECE;
use crate::Mesh;

/// The ranges a sort is divided into, so that each sorts as one piece.
const BUCKETS: usize = 256;

/// One face's use of one undirected edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct EdgeUse {
    /// Vertex indices, lower first, so that both faces sharing an edge produce one key.
    pub edge: (u32, u32),
    pub face: u32,
    /// True when this face walks the edge from the lower index to the higher one.
    pub forward: bool,
}

/// The items of `parts` in order, sorted as a counting sort does it: into ranges of `key`, which
/// is below `keys` and leads the order of the items, and each range on a worker.
pub(super) fn sorted<T: Ord + Send>(
    parts: Vec<Vec<T>>,
    keys: usize,
    key: impl Fn(&T) -> u32,
    task: &TaskContext,
) -> Result<Vec<T>, Cancelled> {
    let mut buckets: Vec<Vec<T>> = (0..BUCKETS).map(|_| Vec::new()).collect();
    for part in parts {
        task.check()?;
        for item in part {
            let bucket = key(&item) as usize * BUCKETS / keys;
            buckets[bucket].push(item);
        }
    }
    task.for_chunks_mut(&mut buckets, 1, |_, one| one[0].sort_unstable())?;
    Ok(buckets.into_iter().flatten().collect())
}

/// Every edge use in the mesh, sorted so uses of the same edge are adjacent.
pub(super) fn edge_uses(mesh: &Mesh, task: &TaskContext) -> Result<Vec<EdgeUse>, Cancelled> {
    let parts = task.map_chunks(&mesh.faces, PIECE, |at, part| {
        let mut uses = Vec::with_capacity(part.len() * 3);
        for (face, corners) in (at * PIECE..).zip(part) {
            for corner in 0..3 {
                let (from, to) = (corners[corner], corners[(corner + 1) % 3]);
                uses.push(EdgeUse {
                    edge: (from.min(to), from.max(to)),
                    face: face as u32,
                    forward: from < to,
                });
            }
        }
        uses
    })?;
    sorted(parts, mesh.vertices.len(), |one| one.edge.0, task)
}

/// Groups a sorted [`edge_uses`] result into one slice per distinct edge.
pub(super) fn edge_groups(uses: &[EdgeUse]) -> impl Iterator<Item = &[EdgeUse]> {
    uses.chunk_by(|a, b| a.edge == b.edge)
}

/// Two faces sharing an edge agree on orientation when they walk it in opposite
/// directions. Equal directions mean one of them is inside out.
pub(super) fn agree(a: &EdgeUse, b: &EdgeUse) -> bool {
    a.forward != b.forward
}

/// Union-find with path halving [Tarjan and van Leeuwen, "Worst-case analysis of set union
/// algorithms", 1984] over face indices: cheap, and the labels do not depend on the order the
/// pairs come in.
pub(super) struct Components {
    parent: Vec<u32>,
}

impl Components {
    /// `len` indices grouped as `pairs` join them.
    pub fn joined(
        len: usize,
        pairs: impl IntoIterator<Item = [u32; 2]>,
        task: &TaskContext,
    ) -> Result<Components, Cancelled> {
        let mut components = Components {
            parent: (0..len as u32).collect(),
        };
        for (at, [a, b]) in pairs.into_iter().enumerate() {
            if at % PIECE == 0 {
                task.check()?;
            }
            let (a, b) = (components.find(a), components.find(b));
            // The higher root hangs under the lower, so a parent is never above its child.
            components.parent[a.max(b) as usize] = a.min(b);
        }
        Ok(components)
    }

    fn find(&mut self, mut node: u32) -> u32 {
        loop {
            let up = self.parent[node as usize];
            if up == node {
                return node;
            }
            let grandparent = self.parent[up as usize];
            self.parent[node as usize] = grandparent;
            node = grandparent;
        }
    }

    /// Dense component label per element, and how many components there are, numbered in
    /// the order of each component's first element.
    pub fn labels(&self) -> (Vec<u32>, usize) {
        // A parent is never above its child, so one pass upwards meets each parent's label
        // before the child's.
        let mut labels = vec![0u32; self.parent.len()];
        let mut count = 0;
        for (node, &up) in self.parent.iter().enumerate() {
            labels[node] = if up as usize == node {
                count += 1;
                count - 1
            } else {
                labels[up as usize]
            };
        }
        (labels, count as usize)
    }
}
