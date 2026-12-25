// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Items kept by the place they are at, for searches near a point.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

/// The cube `cell_mm` across that `at` falls in, of a grid with a corner at the origin.
pub fn cell_of_point(at: Vec3, cell_mm: f32) -> [i32; 3] {
    (at / cell_mm).floor().as_ivec3().to_array()
}

/// The 27 cells of the cube three cells across centred on `cell`, `cell` among them.
pub fn cells_around([x, y, z]: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    (-1..=1).flat_map(move |dx| {
        (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| [x + dx, y + dy, z + dz]))
    })
}

/// Items kept in square buckets of the plate `cell_mm` across, so a search near a point
/// asks the buckets around it rather than every item.
#[derive(Debug, Clone)]
pub struct Buckets<T> {
    cell_mm: f32,
    cells: HashMap<u64, Vec<T>>,
}

impl<T> Buckets<T> {
    /// Empty buckets `cell_mm` across.
    pub fn new(cell_mm: f32) -> Self {
        Self {
            cell_mm,
            cells: HashMap::default(),
        }
    }

    /// Whether nothing is kept.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// How many items are kept, counted bucket by bucket.
    pub fn len(&self) -> usize {
        self.cells.values().map(Vec::len).sum()
    }

    /// The bucket `at` falls in, as its column and row.
    pub fn cell_of(&self, at: Vec2) -> [i32; 2] {
        [
            (at.x / self.cell_mm).floor() as i32,
            (at.y / self.cell_mm).floor() as i32,
        ]
    }

    /// Puts `item` in the bucket `at` falls in.
    pub fn insert(&mut self, at: Vec2, item: T) {
        let key = packed(self.cell_of(at));
        self.cells.entry(key).or_default().push(item);
    }

    /// Keeps of the bucket `at` falls in only what `keep` answers true for.
    pub fn retain_at(&mut self, at: Vec2, keep: impl FnMut(&T) -> bool) {
        if let Some(bucket) = self.cells.get_mut(&packed(self.cell_of(at))) {
            bucket.retain(keep);
        }
    }

    /// Keeps of every bucket only what `keep` answers true for.
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.cells.retain(|_, bucket| {
            bucket.retain(&mut keep);
            !bucket.is_empty()
        });
    }

    /// Everything in the bucket `at` falls in.
    pub fn at(&self, at: Vec2) -> &[T] {
        self.cells
            .get(&packed(self.cell_of(at)))
            .map_or(&[], Vec::as_slice)
    }

    /// Everything in the nine buckets around the one `at` falls in.
    pub fn around(&self, at: Vec2) -> impl Iterator<Item = &T> {
        let [x, y] = self.cell_of(at);
        self.span([x - 1, y - 1], [x + 1, y + 1])
    }

    /// Everything in the buckets the box `min`..`max` meets.
    pub fn within(&self, min: Vec2, max: Vec2) -> impl Iterator<Item = &T> {
        self.span(self.cell_of(min), self.cell_of(max))
    }

    /// Gives back what the buckets hold room for and no longer use.
    pub fn shrink_to_fit(&mut self) {
        self.cells.shrink_to_fit();
    }

    /// Every item kept, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.cells.values().flatten()
    }

    fn span(&self, low: [i32; 2], high: [i32; 2]) -> impl Iterator<Item = &T> {
        (low[1]..=high[1])
            .flat_map(move |y| (low[0]..=high[0]).map(move |x| packed([x, y])))
            .filter_map(|key| self.cells.get(&key))
            .flatten()
    }
}

impl<T: Clone> Buckets<T> {
    /// Puts `item` in every bucket the box `min`..`max` meets.
    pub fn insert_over(&mut self, min: Vec2, max: Vec2, item: &T) {
        let (low, high) = (self.cell_of(min.min(max)), self.cell_of(min.max(max)));
        for y in low[1]..=high[1] {
            for x in low[0]..=high[0] {
                let bucket = self.cells.entry(packed([x, y])).or_default();
                bucket.push(item.clone());
            }
        }
    }
}

/// A bucket as one word, which hashes in one step where a pair of integers hashes a byte
/// at a time.
fn packed([x, y]: [i32; 2]) -> u64 {
    (u64::from(x as u32) << 32) | u64::from(y as u32)
}
