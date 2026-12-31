// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The cells a model covers as seen from above.

use std::sync::Arc;

use glam::{DAffine3, DVec2};
use vulcan_task::{Cancelled, TaskContext};

use crate::{Box3, Mesh};

/// The edge of one cell of the packing grid, millimetres. Packing is exact to this, and the
/// cost of the search follows its square.
pub(super) const CELL_MM: f64 = 1.0;

/// The triangles rasterised between two looks at whether the task is cancelled.
const FACES_AT_ONCE: usize = 4096;

const BITS: usize = 64;

/// Cells of a mask, one bit each, packed into 64-bit words a row at a time. Words make testing a
/// part against the plate an `and` of a few words a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mask {
    words: Vec<u64>,
    width: usize,
    height: usize,
    /// Words in one row.
    stride: usize,
}

impl Mask {
    pub(super) fn empty(width: usize, height: usize) -> Self {
        let stride = width.div_ceil(BITS);
        Self {
            words: vec![0; stride * height],
            width,
            height,
            stride,
        }
    }

    pub(super) fn width(&self) -> usize {
        self.width
    }

    pub(super) fn height(&self) -> usize {
        self.height
    }

    pub(super) fn count(&self) -> usize {
        self.words
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    pub(super) fn set(&mut self, x: usize, y: usize) {
        if x >= self.width || y >= self.height {
            return;
        }
        self.words[y * self.stride + x / BITS] |= 1 << (x % BITS);
    }

    pub(super) fn get(&self, x: usize, y: usize) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        self.words[y * self.stride + x / BITS] & (1 << (x % BITS)) != 0
    }

    /// Whether this mask, laid down with its corner at `(at_x, at_y)`, touches anything
    /// already set in `other` or leaves it.
    pub(super) fn hits(&self, other: &Mask, at_x: usize, at_y: usize) -> bool {
        if at_x + self.width > other.width || at_y + self.height > other.height {
            return true;
        }
        let (word_shift, bit_shift) = (at_x / BITS, at_x % BITS);
        (0..self.height).any(|y| {
            let target = &other.words[(at_y + y) * other.stride..][..other.stride];
            let source = &self.words[y * self.stride..][..self.stride];
            source.iter().enumerate().any(|(word, &bits)| {
                if bits == 0 {
                    return false;
                }
                let [low, high] = shifted_word(bits, bit_shift);
                let meets = |at: usize, bits: u64| target.get(at).map_or(0, |t| t & bits);
                meets(word + word_shift, low) | meets(word + word_shift + 1, high) != 0
            })
        })
    }

    /// Ors this mask into `other` with its corner at `(at_x, at_y)`.
    pub(super) fn paint(&self, other: &mut Mask, at_x: usize, at_y: usize) {
        let mut row = Vec::with_capacity(other.stride);
        for y in 0..self.height {
            if at_y + y >= other.height {
                break;
            }
            self.shifted_row(y, at_x, other.stride, &mut row);
            let target = &mut other.words[(at_y + y) * other.stride..][..other.stride];
            for (word, shifted) in target.iter_mut().zip(&row) {
                *word |= shifted;
            }
        }
    }

    /// The mask grown by `cells` in every direction, which is how a gap is kept. The result
    /// is `cells` bigger on each side; its corner sits `cells` before the original's.
    pub(super) fn grown(&self, cells: usize) -> Mask {
        if cells == 0 {
            return self.clone();
        }
        let mut grown = Mask::empty(self.width + 2 * cells, self.height + 2 * cells);
        for y in 0..self.height {
            for x in 0..self.width {
                if !self.get(x, y) {
                    continue;
                }
                for dy in y..=(y + 2 * cells) {
                    for dx in x..=(x + 2 * cells) {
                        grown.set(dx, dy);
                    }
                }
            }
        }
        grown
    }

    /// The mask without its first `columns` columns and first `rows` rows.
    pub(super) fn cut(&self, columns: usize, rows: usize) -> Mask {
        let mut rest = Mask::empty(
            self.width.saturating_sub(columns),
            self.height.saturating_sub(rows),
        );
        for y in 0..rest.height {
            for x in 0..rest.width {
                if self.get(x + columns, y + rows) {
                    rest.set(x, y);
                }
            }
        }
        rest
    }

    /// The mask turned a quarter counter-clockwise about its middle: cell `(x, y)` lands on
    /// `(height - 1 - y, x)`.
    fn quarter_turned(&self) -> Mask {
        let mut turned = Mask::empty(self.height, self.width);
        for y in 0..self.height {
            for x in 0..self.width {
                if self.get(x, y) {
                    turned.set(self.height - 1 - y, x);
                }
            }
        }
        turned
    }

    /// One row of this mask shifted right by `at_x` bits, written into `out` as `stride`
    /// words. A row crosses word boundaries, so the shift carries between words.
    fn shifted_row(&self, y: usize, at_x: usize, stride: usize, out: &mut Vec<u64>) {
        out.clear();
        out.resize(stride, 0);

        let word_shift = at_x / BITS;
        let bit_shift = at_x % BITS;
        for word in 0..self.stride {
            let source = self.words[y * self.stride + word];
            if source == 0 {
                continue;
            }
            let [low, high] = shifted_word(source, bit_shift);
            for (at, bits) in [(word + word_shift, low), (word + word_shift + 1, high)] {
                if let Some(slot) = out.get_mut(at) {
                    *slot |= bits;
                }
            }
        }
    }
}

/// `bits` shifted up by `bit_shift` < 64: what stays in its word, and what carries into the next.
#[inline]
fn shifted_word(bits: u64, bit_shift: usize) -> [u64; 2] {
    // Shifting a u64 by 64 is undefined, and a zero shift carries nothing.
    let carried = if bit_shift > 0 {
        bits >> (BITS - bit_shift)
    } else {
        0
    };
    [bits << bit_shift, carried]
}

/// The shadow that a model, or a group that moves as one piece, casts on the plate, in cells
/// of 1 mm.
#[derive(Debug, Clone, PartialEq)]
pub struct Footprint {
    pub(super) mask: Mask,
    /// Where cell (0, 0) starts, in plate millimetres.
    pub(super) corner_mm: DVec2,
}

impl Footprint {
    /// The cells covered by `parts`, each a mesh with its placement on the plate. Edges are
    /// walked too, so a sliver thinner than a cell still marks its cells: the mask must cover.
    pub fn of(parts: &[(Arc<Mesh>, DAffine3)], task: &TaskContext) -> Result<Footprint, Cancelled> {
        let mut placed: Vec<Vec<DVec2>> = Vec::with_capacity(parts.len());
        for (mesh, placement) in parts {
            task.check()?;
            let corners = (mesh.vertices.iter())
                .map(|corner| placement.transform_point3(corner.as_dvec3()).truncate());
            placed.push(corners.collect());
        }
        let bounds = Box3::of(placed.iter().flatten().map(|point| point.extend(0.0)));
        let (low, high) = bounds.map_or_else(Default::default, |bounds| {
            (bounds.min.truncate(), bounds.max.truncate())
        });
        let cells = ((high - low) / CELL_MM).ceil();
        let mut mask = Mask::empty((cells.x as usize).max(1), (cells.y as usize).max(1));
        for ((mesh, _), points) in parts.iter().zip(&placed) {
            for faces in mesh.faces.chunks(FACES_AT_ONCE) {
                task.check()?;
                for face in faces {
                    fill(&mut mask, face.map(|corner| points[corner as usize] - low));
                }
            }
        }
        Ok(Footprint {
            mask,
            corner_mm: low,
        })
    }

    /// The footprint turned a quarter counter-clockwise about the middle of its cells.
    pub(super) fn quarter_turned(&self) -> Self {
        let mut turned = Self {
            mask: self.mask.quarter_turned(),
            corner_mm: DVec2::ZERO,
        };
        turned.corner_mm = self.middle_mm() - turned.size_mm() / 2.0;
        turned
    }

    /// How far the cells reach across and deep, millimetres.
    pub(super) fn size_mm(&self) -> DVec2 {
        DVec2::new(self.mask.width() as f64, self.mask.height() as f64) * CELL_MM
    }

    /// The middle of the cells, plate millimetres.
    pub(super) fn middle_mm(&self) -> DVec2 {
        self.corner_mm + self.size_mm() / 2.0
    }

    /// The cells the model covers.
    pub(super) fn area_cells(&self) -> usize {
        self.mask.count()
    }
}

/// Marks every cell a triangle covers, and every cell its edges cross.
fn fill(mask: &mut Mask, corners: [DVec2; 3]) {
    let low = corners[0].min(corners[1]).min(corners[2]) / CELL_MM;
    let high = corners[0].max(corners[1]).max(corners[2]) / CELL_MM;

    for y in low.y.floor().max(0.0) as usize..=(high.y.floor().max(0.0) as usize) {
        for x in low.x.floor().max(0.0) as usize..=(high.x.floor().max(0.0) as usize) {
            let centre = DVec2::new(x as f64 + 0.5, y as f64 + 0.5) * CELL_MM;
            if inside(corners, centre) {
                mask.set(x, y);
            }
        }
    }

    for edge in 0..3 {
        walk(mask, corners[edge], corners[(edge + 1) % 3]);
    }
}

fn inside(corners: [DVec2; 3], point: DVec2) -> bool {
    let side = |a: DVec2, b: DVec2| (b - a).perp_dot(point - a);
    let (first, second, third) = (
        side(corners[0], corners[1]),
        side(corners[1], corners[2]),
        side(corners[2], corners[0]),
    );
    (first >= 0.0 && second >= 0.0 && third >= 0.0)
        || (first <= 0.0 && second <= 0.0 && third <= 0.0)
}

/// Marks the cells a segment passes through, sampling it every half cell.
fn walk(mask: &mut Mask, from: DVec2, to: DVec2) {
    let steps = ((to - from).length() / (CELL_MM / 2.0)).ceil().max(1.0) as usize;
    for step in 0..=steps {
        let point = from.lerp(to, step as f64 / steps as f64) / CELL_MM;
        if point.x >= 0.0 && point.y >= 0.0 {
            mask.set(point.x.floor() as usize, point.y.floor() as usize);
        }
    }
}
