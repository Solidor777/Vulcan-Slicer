// SPDX-License-Identifier: AGPL-3.0-only
//! The overhanging faces of a model, joined from the pieces each layer has of them.
//!
//! Source: connected component labelling with union-find over the layers (Galler and Fischer, "An
//! improved equivalence algorithm", 1964). Chosen because it keeps only the pieces of the last
//! millimetre of layers and a count for each, where joining the triangles of the mesh needs the
//! neighbours of millions of them.

use std::collections::VecDeque;

use super::field::Field;

/// The faces that one range of angles makes of the layers taken so far.
#[derive(Default)]
pub(super) struct Faces {
    /// For each piece the one it is joined to, itself at a root, and at a root the cells of the
    /// face.
    pieces: Vec<(u32, u64)>,
    /// The pieces of the last layers, each with its layer.
    recent: VecDeque<(usize, u32, Field)>,
}

impl Faces {
    /// Takes the pieces of layer `number`, joining each to the faces of the `window` layers under
    /// it that it goes on from, and answers the number of the first of them; the rest follow it.
    pub fn add(&mut self, number: usize, window: usize, pieces: Vec<Field>) -> u32 {
        while self
            .recent
            .front()
            .is_some_and(|(layer, ..)| layer + window < number)
        {
            self.recent.pop_front();
        }
        let first = self.pieces.len() as u32;
        let below = self.recent.len();
        for piece in pieces {
            let id = self.pieces.len() as u32;
            let cells = piece.cell_count();
            self.pieces.push((id, cells));
            for at in 0..below {
                let (_, other, old) = &self.recent[at];
                // A face goes on beside where it was; one over another is a second face.
                if old.adjoins(&piece) && piece.without(old).cell_count() == cells {
                    let other = *other;
                    self.join(other, id);
                }
            }
            self.recent.push_back((number, id, piece));
        }
        first
    }

    /// The cells of the face piece `id` is part of.
    pub fn cells(&mut self, id: u32) -> u64 {
        let root = self.root(id);
        self.pieces[root as usize].1
    }

    /// The piece that names the face piece `id` is part of.
    pub(super) fn root(&mut self, mut at: u32) -> u32 {
        while self.pieces[at as usize].0 != at {
            let up = self.pieces[self.pieces[at as usize].0 as usize].0;
            self.pieces[at as usize].0 = up;
            at = up;
        }
        at
    }

    fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.pieces[b as usize].0 = a;
            self.pieces[a as usize].1 += self.pieces[b as usize].1;
        }
    }
}
