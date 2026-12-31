// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Packing the outlines of models onto the plate.
//!
//! Source: Encrust's arranger. Outlines are bitmaps, so that concave models nest without a
//! polygon boolean.

mod aside;
mod mask;
mod occupied;

use glam::DVec2;
use vulcan_task::{Cancelled, TaskContext};

use aside::set_aside;
use mask::CELL_MM;
pub use mask::Footprint;
use occupied::{Occupied, all_clear};

#[cfg(test)]
mod tests;

vulcan_prof::group!(ARRANGE, "arrange");

/// What the person chooses about arranging.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrangeSettings {
    /// The room left between one model and the next, millimetres.
    pub gap_mm: f64,
    /// How far from the edge of the plate a model stays where there is room, millimetres.
    pub edge_mm: f64,
    /// Whether a model may be turned a quarter about the vertical.
    pub turns: bool,
}

impl Default for ArrangeSettings {
    fn default() -> Self {
        Self {
            gap_mm: 3.0,
            edge_mm: 2.0,
            turns: true,
        }
    }
}

/// Where one item goes: first the turn, then the shift. Height is not touched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    /// Which of the items given to [`arrange`] this is; 0 for every copy of [`fill`].
    pub index: usize,
    /// Quarter turns counter-clockwise about the vertical through `about`.
    pub quarter_turns: u8,
    /// The middle of the item's outline before it moves, millimetres.
    pub about: DVec2,
    /// How far the item then moves across the plate, millimetres.
    pub shift: DVec2,
    /// Whether it found no room and stands past the right edge of the plate.
    pub beside: bool,
}

/// The place of every item on a plate `plate_mm` wide and deep with its corner at the origin,
/// by index. What finds no room stands past the right edge. A plate whose models already stand
/// clear is left as it is when packing would leave some out.
pub fn arrange(
    items: &[Footprint],
    plate_mm: DVec2,
    settings: &ArrangeSettings,
    task: &TaskContext,
) -> Result<Vec<Moved>, Cancelled> {
    let packed = best_packing(items, plate_mm, settings, task)?;
    let mut moved = packed.moved;
    if !packed.left_out.is_empty() {
        if all_clear(items, plate_mm, settings) {
            let still = |(index, item): (usize, &Footprint)| Moved {
                index,
                quarter_turns: 0,
                about: item.middle_mm(),
                shift: DVec2::ZERO,
                beside: false,
            };
            return Ok(items.iter().enumerate().map(still).collect());
        }
        moved.extend(set_aside(
            items,
            &packed.left_out,
            plate_mm,
            settings,
            task,
        )?);
    }
    moved.sort_by_key(|one| one.index);
    Ok(moved)
}

/// The places of copies of `item` on a plate `plate_mm` wide and deep with its corner at the
/// origin: as many as find room, at most `most`. What stands as `standing` stays where it is.
pub fn fill(
    standing: &[Footprint],
    item: &Footprint,
    plate_mm: DVec2,
    settings: &ArrangeSettings,
    most: usize,
    task: &TaskContext,
) -> Result<Vec<Moved>, Cancelled> {
    vulcan_prof::scope!(ARRANGE, "fill");
    let by = |packing, settings: &ArrangeSettings| {
        fill_by(standing, item, plate_mm, settings, packing, most, task)
    };
    // As in [`best_packing`]: the packing that fits more, tried again flush with the edge.
    let by_pile = by(Packing::Pile, settings)?;
    let by_rows = by(Packing::Rows, settings)?;
    let (best, packing) = if by_rows.len() > by_pile.len() {
        (by_rows, Packing::Rows)
    } else {
        (by_pile, Packing::Pile)
    };
    if best.len() < most && settings.edge_mm > 0.0 {
        let flush = ArrangeSettings {
            edge_mm: 0.0,
            ..*settings
        };
        let placed = by(packing, &flush)?;
        if placed.len() > best.len() {
            return Ok(placed);
        }
    }
    Ok(best)
}

/// Lays copies of `item` round `standing` until none fits or `most` are laid.
fn fill_by(
    standing: &[Footprint],
    item: &Footprint,
    plate_mm: DVec2,
    settings: &ArrangeSettings,
    packing: Packing,
    most: usize,
    task: &TaskContext,
) -> Result<Vec<Moved>, Cancelled> {
    let Some((edge, inner)) = inside_edge(plate_mm, settings) else {
        return Ok(Vec::new());
    };
    let gap = gap_cells(settings);
    let mut plate = Occupied::empty(inner.0 + 2 * gap, inner.1 + 2 * gap);
    let mut pile = (0, 0);
    for one in standing {
        task.check()?;
        // A piece that stands between two cells takes both; rounding alone does not.
        let at = one.corner_mm / CELL_MM - DVec2::splat(edge as f64);
        let (low, high) = ((at + SLACK).floor(), (at - SLACK).ceil());
        for y in [low.y, high.y] {
            for x in [low.x, high.x] {
                plate.paint(one, gap, x as isize, y as isize);
            }
        }
        let end = high.max(DVec2::ZERO);
        pile = (
            pile.0.max((end.x as usize + one.mask.width()).min(inner.0)),
            pile.1
                .max((end.y as usize + one.mask.height()).min(inner.1)),
        );
    }
    let mut placed = Vec::new();
    while placed.len() < most {
        let room = Room {
            inner,
            gap,
            pile,
            packing,
            turns: settings.turns,
        };
        let Some((part, turned, (x, y))) = fit(item, &plate, &room, task)? else {
            break;
        };
        plate.paint(&part, gap, x.cast_signed(), y.cast_signed());
        pile = (
            pile.0.max(x + part.mask.width()),
            pile.1.max(y + part.mask.height()),
        );
        let corner = DVec2::new((x + edge) as f64, (y + edge) as f64) * CELL_MM;
        placed.push(Moved {
            index: 0,
            quarter_turns: u8::from(turned),
            about: item.middle_mm(),
            shift: corner - part.corner_mm,
            beside: false,
        });
    }
    Ok(placed)
}

/// How far a corner may miss a cell by and still count as on it, in cells.
const SLACK: f64 = 1e-6;

/// The cells of the edge of the plate, and those of the plate inside it, or `None` where nothing
/// is left inside.
fn inside_edge(plate_mm: DVec2, settings: &ArrangeSettings) -> Option<(usize, Cells)> {
    let edge = (settings.edge_mm / CELL_MM).ceil().max(0.0) as usize;
    let width = (plate_mm.x / CELL_MM).floor() as usize;
    let height = (plate_mm.y / CELL_MM).floor() as usize;
    (width > 2 * edge && height > 2 * edge).then(|| (edge, (width - 2 * edge, height - 2 * edge)))
}

/// The gap, in cells.
fn gap_cells(settings: &ArrangeSettings) -> usize {
    (settings.gap_mm / CELL_MM).ceil().max(0.0) as usize
}

/// The plate as one packing left it.
struct Packed {
    moved: Vec<Moved>,
    /// The items that found no room, in the order they were given.
    left_out: Vec<usize>,
    /// The cells the pile covers, as a rectangle.
    pile_cells: usize,
}

impl Packed {
    /// Least first: how many it leaves out, then how large its pile is.
    fn rank(&self) -> (usize, usize) {
        (self.left_out.len(), self.pile_cells)
    }
}

/// How an item chooses its cell: the one leaving the smallest pile, turned a quarter where that
/// is smaller, or the first free one row by row, as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Packing {
    Pile,
    Rows,
}

/// Of both packings, the one that fits more, then leaves the smaller pile; that one alone is
/// tried again flush with the edge where it left some out.
fn best_packing(
    items: &[Footprint],
    plate_mm: DVec2,
    settings: &ArrangeSettings,
    task: &TaskContext,
) -> Result<Packed, Cancelled> {
    let by_pile = pack(items, plate_mm, settings, Packing::Pile, task)?;
    let by_rows = pack(items, plate_mm, settings, Packing::Rows, task)?;
    let (best, packing) = if by_rows.rank() < by_pile.rank() {
        (by_rows, Packing::Rows)
    } else {
        (by_pile, Packing::Pile)
    };
    if !best.left_out.is_empty() && settings.edge_mm > 0.0 {
        let flush = ArrangeSettings {
            edge_mm: 0.0,
            ..*settings
        };
        let packed = pack(items, plate_mm, &flush, packing, task)?;
        if packed.rank() < best.rank() {
            return Ok(packed);
        }
    }
    Ok(best)
}

/// A cell, or a count of cells across and deep.
type Cells = (usize, usize);

/// Lays `items` largest first into the near left corner of the plate inside its edge, then
/// moves the pile to the middle.
fn pack(
    items: &[Footprint],
    plate_mm: DVec2,
    settings: &ArrangeSettings,
    packing: Packing,
    task: &TaskContext,
) -> Result<Packed, Cancelled> {
    let Some((edge, inner)) = inside_edge(plate_mm, settings) else {
        return Ok(Packed {
            moved: Vec::new(),
            left_out: (0..items.len()).collect(),
            pile_cells: 0,
        });
    };
    let gap = gap_cells(settings);

    // The plate carries a border of `gap` cells so that the room painted round an item at the
    // edge has somewhere to land.
    let mut plate = Occupied::empty(inner.0 + 2 * gap, inner.1 + 2 * gap);
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse(items[index].area_cells()));
    let mut laid: Vec<(usize, bool, Footprint, Cells)> = Vec::new();
    let mut left_out = Vec::new();
    let mut pile = (0, 0);
    for index in order {
        let room = Room {
            inner,
            gap,
            pile,
            packing,
            turns: settings.turns,
        };
        let Some((part, turned, (x, y))) = fit(&items[index], &plate, &room, task)? else {
            left_out.push(index);
            continue;
        };
        plate.paint(&part, gap, x.cast_signed(), y.cast_signed());
        pile = (
            pile.0.max(x + part.mask.width()),
            pile.1.max(y + part.mask.height()),
        );
        laid.push((index, turned, part, (x, y)));
    }

    let middle = (
        edge + inner.0.saturating_sub(pile.0) / 2,
        edge + inner.1.saturating_sub(pile.1) / 2,
    );
    let moved = (laid.into_iter())
        .map(|(index, turned, part, (x, y))| {
            let corner = DVec2::new((x + middle.0) as f64, (y + middle.1) as f64) * CELL_MM;
            Moved {
                index,
                quarter_turns: u8::from(turned),
                about: items[index].middle_mm(),
                shift: corner - part.corner_mm,
                beside: false,
            }
        })
        .collect();
    left_out.sort_unstable();
    Ok(Packed {
        moved,
        left_out,
        pile_cells: pile.0 * pile.1,
    })
}

/// What an item is fitted into.
struct Room {
    inner: Cells,
    gap: usize,
    /// The cells the pile covers so far.
    pile: Cells,
    packing: Packing,
    turns: bool,
}

/// How a place for an item ranks, least first: the area of the pile it leaves, then its row
/// and column.
type PileScore = (usize, usize, usize);

/// `item` as it stands or, piling, turned a quarter where that covers other cells, whichever
/// scores better, with whether it turned and its corner cell.
fn fit(
    item: &Footprint,
    plate: &Occupied,
    room: &Room,
    task: &TaskContext,
) -> Result<Option<(Footprint, bool, Cells)>, Cancelled> {
    let turned = (room.turns && room.packing == Packing::Pile)
        .then(|| item.quarter_turned())
        .filter(|turned| turned.mask != item.mask);
    let still = best_fit(item, plate, room, task)?;
    let turned_fit = match &turned {
        Some(part) => best_fit(part, plate, room, task)?,
        None => None,
    };
    Ok(match (still, turned, turned_fit) {
        (still, Some(part), Some((at, score))) if still.is_none_or(|(_, other)| score < other) => {
            Some((part, true, at))
        }
        (still, ..) => still.map(|(at, _)| (item.clone(), false, at)),
    })
}

/// Of the leftmost free cell in each row, the one leaving the smallest pile, or by rows the
/// first; rows past the pile's top only grow it.
fn best_fit(
    part: &Footprint,
    plate: &Occupied,
    room: &Room,
    task: &TaskContext,
) -> Result<Option<(Cells, PileScore)>, Cancelled> {
    let (width, height) = (part.mask.width(), part.mask.height());
    let Room {
        inner, gap, pile, ..
    } = *room;
    if width > inner.0 || height > inner.1 {
        return Ok(None);
    }
    let mut best: Option<(Cells, PileScore)> = None;
    for y in 0..=inner.1 - height {
        task.check()?;
        if y > pile.1 && best.is_some() {
            break;
        }
        let Some(x) = (0..=inner.0 - width)
            .find(|x| !plate.hits(part, (x + gap).cast_signed(), (y + gap).cast_signed()))
        else {
            continue;
        };
        let grown = ((x + width).max(pile.0), (y + height).max(pile.1));
        let score = (grown.0 * grown.1, y, x);
        if room.packing == Packing::Rows {
            return Ok(Some(((x, y), score)));
        }
        if best.is_none_or(|(_, best)| score < best) {
            best = Some(((x, y), score));
        }
    }
    Ok(best)
}
