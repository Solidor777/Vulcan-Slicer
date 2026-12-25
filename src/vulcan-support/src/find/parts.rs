// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The connected pieces of a field.
//!
//! Source: connected component labelling by runs with union-find (He, Chao and Suzuki, "A
//! run-based two-scan labeling algorithm", 2008). Chosen because its cost follows the spans of a
//! field, not its cells.

use super::field::{Field, Span};

impl Field {
    /// The connected pieces of this field, spans that touch corner to corner counting as
    /// one piece. Ordered bottom row first, which is what keeps a run repeatable.
    pub fn pieces(&self) -> Vec<Self> {
        let (labels, count) = self.labelled();
        pieces_of(self, &labels, count)
    }

    /// The piece each span belongs to, and how many pieces there are.
    fn labelled(&self) -> (Vec<u32>, usize) {
        if self.is_empty() {
            return (Vec::new(), 0);
        }

        let mut sets = DisjointSets::default();
        let mut labels: Vec<usize> = Vec::with_capacity(self.spans.len());
        let mut previous = 0..0usize;
        for edges in self.starts.windows(2) {
            let row = edges[0] as usize..edges[1] as usize;
            // Both rows run left to right, so the spans under this one are found by
            // walking the row below forwards and never going back.
            let mut under = previous.start;
            for at in row.clone() {
                let span = self.spans[at];
                while under < previous.end && self.spans[under].x1 < span.x0 {
                    under += 1;
                }
                let mut label = sets.make();
                let mut ahead = under;
                while ahead < previous.end && self.spans[ahead].x0 <= span.x1 {
                    label = sets.union(label, labels[ahead]);
                    ahead += 1;
                }
                labels.push(label);
            }
            previous = row;
        }

        // Rows are walked upwards, so a piece is first seen on its own lowest row, which
        // is the order the pieces are numbered in and what keeps a run repeatable.
        let mut number = vec![u32::MAX; labels.len()];
        let mut count = 0u32;
        let numbered = labels
            .into_iter()
            .map(|label| {
                let root = sets.find(label);
                if number[root] == u32::MAX {
                    number[root] = count;
                    count += 1;
                }
                number[root]
            })
            .collect();

        (numbered, count as usize)
    }
}

/// The pieces `labels` cuts `field` into, in the order they are numbered.
fn pieces_of(field: &Field, labels: &[u32], count: usize) -> Vec<Field> {
    let mut pieces: Vec<Vec<(i32, Span)>> = vec![Vec::new(); count];
    let mut at = 0;
    for (y, spans) in field.rows() {
        for span in spans {
            pieces[labels[at] as usize].push((y, *span));
            at += 1;
        }
    }
    pieces.into_iter().map(Field::of_spans).collect()
}

/// Union-find over span labels, for collecting the pieces of a field.
#[derive(Debug, Default)]
struct DisjointSets {
    parent: Vec<usize>,
}

impl DisjointSets {
    fn make(&mut self) -> usize {
        self.parent.push(self.parent.len());
        self.parent.len() - 1
    }

    fn find(&mut self, mut node: usize) -> usize {
        while self.parent[node] != node {
            self.parent[node] = self.parent[self.parent[node]];
            node = self.parent[node];
        }
        node
    }

    fn union(&mut self, a: usize, b: usize) -> usize {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parent[b] = a;
        }
        a
    }
}
