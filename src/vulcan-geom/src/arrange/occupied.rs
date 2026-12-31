// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! What of the plate is taken.

use glam::DVec2;

use super::ArrangeSettings;
use super::mask::{CELL_MM, Footprint, Mask};

/// The cells that models stand on, with the room round them.
#[derive(Debug, Clone)]
pub(super) struct Occupied(Mask);

impl Occupied {
    pub(super) fn empty(width: usize, height: usize) -> Self {
        Self(Mask::empty(width, height))
    }

    /// Marks a cell no model may cover.
    pub(super) fn block(&mut self, x: usize, y: usize) {
        self.0.set(x, y);
    }

    /// Whether `footprint`, its corner at cell `(x, y)`, meets what is laid or leaves the plate.
    pub(super) fn hits(&self, footprint: &Footprint, x: isize, y: isize) -> bool {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
            return true;
        };
        footprint.mask.hits(&self.0, x, y)
    }

    /// Lays `footprint` grown by `gap` cells, the corner of the grown mask at cell `(x, y)`; what
    /// falls off the plate is left away.
    pub(super) fn paint(&mut self, footprint: &Footprint, gap: usize, x: isize, y: isize) {
        let mut grown = footprint.mask.grown(gap);
        if x < 0 || y < 0 {
            grown = grown.cut(x.min(0).unsigned_abs(), y.min(0).unsigned_abs());
        }
        let (x, y) = (x.max(0).unsigned_abs(), y.max(0).unsigned_abs());
        grown.paint(&mut self.0, x, y);
    }
}

/// The cells of an area of the plate, with a border of blocked cells round it wide enough to
/// paint a footprint grown by the gap.
pub(super) struct Grid {
    origin_mm: DVec2,
    /// The cells of the area itself, across and deep.
    cells: (usize, usize),
    /// The blocked cells on each side.
    border: usize,
    /// The gap, in cells.
    gap: usize,
}

impl Grid {
    /// The area `size_mm` wide and deep with its corner at `low_mm`.
    pub(super) fn over(low_mm: DVec2, size_mm: DVec2, gap_mm: f64) -> Self {
        let cells = (size_mm / CELL_MM).floor();
        let gap = (gap_mm / CELL_MM).ceil().max(0.0) as usize;
        let border = gap + 1;
        Self {
            origin_mm: low_mm - DVec2::splat(border as f64 * CELL_MM),
            cells: (cells.x as usize, cells.y as usize),
            border,
            gap,
        }
    }

    /// An empty plate on these cells, the border blocked.
    pub(super) fn occupied(&self) -> Occupied {
        let size = (
            self.cells.0 + 2 * self.border,
            self.cells.1 + 2 * self.border,
        );
        let across = self.border..self.border + self.cells.0;
        let deep = self.border..self.border + self.cells.1;
        let mut plate = Occupied::empty(size.0, size.1);
        for y in 0..size.1 {
            for x in 0..size.0 {
                if !(across.contains(&x) && deep.contains(&y)) {
                    plate.block(x, y);
                }
            }
        }
        plate
    }

    /// Lays `footprint` on `plate` with its corner at cell `at`, grown by the gap.
    pub(super) fn paint(&self, plate: &mut Occupied, footprint: &Footprint, at: (isize, isize)) {
        let gap = self.gap.cast_signed();
        plate.paint(footprint, self.gap, at.0 - gap, at.1 - gap);
    }

    /// The cell a footprint cornered at `corner_mm` starts in, the nearest.
    pub(super) fn cell_of(&self, corner_mm: DVec2) -> (isize, isize) {
        let at = ((corner_mm - self.origin_mm) / CELL_MM).round();
        (at.x as isize, at.y as isize)
    }

    /// Where cell `(x, y)` starts, plate millimetres.
    pub(super) fn corner_of(&self, (x, y): (isize, isize)) -> DVec2 {
        self.origin_mm + DVec2::new(x as f64, y as f64) * CELL_MM
    }

    /// The lowest and highest corner cells `part` may take inside the area, or `None` where it
    /// is wider or deeper than the area.
    pub(super) fn corners_for(&self, part: &Footprint) -> Option<((isize, isize), (isize, isize))> {
        let over = (
            self.cells.0.checked_sub(part.mask.width())?,
            self.cells.1.checked_sub(part.mask.height())?,
        );
        let low = self.border.cast_signed();
        Some((
            (low, low),
            (low + over.0.cast_signed(), low + over.1.cast_signed()),
        ))
    }
}

/// Whether each of `footprints` stands on a plate `plate_mm` wide and deep where it is, clear
/// of the others, read one by one and given up at the first that is not: no search.
pub(super) fn all_clear(
    footprints: &[Footprint],
    plate_mm: DVec2,
    settings: &ArrangeSettings,
) -> bool {
    let grid = Grid::over(DVec2::ZERO, plate_mm, settings.gap_mm);
    let mut plate = grid.occupied();
    footprints.iter().all(|footprint| {
        let at = grid.cell_of(footprint.corner_mm);
        let clear = !plate.hits(footprint, at.0, at.1);
        if clear {
            grid.paint(&mut plate, footprint, at);
        }
        clear
    })
}
