// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Standing what found no room past the right edge of the plate.

use glam::DVec2;
use vulcan_task::{Cancelled, TaskContext};

use super::mask::{CELL_MM, Footprint};
use super::occupied::{Grid, Occupied};
use super::{ArrangeSettings, Moved};

/// Where each item of `left_out`, which found no room on the plate, stands instead: past its
/// right edge, clear of one another, largest first. One already clear there stays.
pub(super) fn set_aside(
    items: &[Footprint],
    left_out: &[usize],
    plate_mm: DVec2,
    settings: &ArrangeSettings,
    task: &TaskContext,
) -> Result<Vec<Moved>, Cancelled> {
    let gap = settings.gap_mm.max(0.0);
    // A strip wide enough for all of them side by side, and deep enough for the deepest.
    let width: f64 = (left_out.iter())
        .map(|&index| items[index].size_mm().x + gap)
        .sum();
    let depth = (left_out.iter())
        .map(|&index| items[index].size_mm().y + CELL_MM)
        .fold(plate_mm.y, f64::max);
    let low = DVec2::new(plate_mm.x + gap, 0.0);
    let grid = Grid::over(low, DVec2::new(width + gap, depth), gap);
    let mut plate = grid.occupied();

    let mut order = left_out.to_vec();
    order.sort_by_key(|&index| std::cmp::Reverse(items[index].area_cells()));
    let mut moved = Vec::with_capacity(order.len());
    for index in order {
        let item = &items[index];
        let Some((at, shift)) = spot_for(&plate, item, &grid, task)? else {
            continue;
        };
        grid.paint(&mut plate, item, at);
        moved.push(Moved {
            index,
            quarter_turns: 0,
            about: item.middle_mm(),
            shift,
            beside: true,
        });
    }
    Ok(moved)
}

/// A corner cell of the grid, and how far a footprint moves to stand in it, millimetres.
type Spot = ((isize, isize), DVec2);

/// The corner cell `part` takes on `plate`, and how far it moves to get there: where it is if
/// clear, else the free cell nearest.
fn spot_for(
    plate: &Occupied,
    part: &Footprint,
    grid: &Grid,
    task: &TaskContext,
) -> Result<Option<Spot>, Cancelled> {
    let wanted = grid.cell_of(part.corner_mm);
    if !plate.hits(part, wanted.0, wanted.1) {
        // Within half a cell of where it is, which the gap covers: it stays.
        return Ok(Some((wanted, DVec2::ZERO)));
    }
    let found = nearest_free(plate, part, grid, wanted, task)?;
    Ok(found.map(|at| (at, grid.corner_of(at) - part.corner_mm)))
}

/// The free corner cell for `part` nearest `wanted` brought inside. A ring of Chebyshev radius
/// `r` holds nothing nearer than `r`, so the search stops early.
fn nearest_free(
    plate: &Occupied,
    part: &Footprint,
    grid: &Grid,
    wanted: (isize, isize),
    task: &TaskContext,
) -> Result<Option<(isize, isize)>, Cancelled> {
    let Some((low, high)) = grid.corners_for(part) else {
        return Ok(None);
    };
    let start = (wanted.0.clamp(low.0, high.0), wanted.1.clamp(low.1, high.1));
    let reach = (high.0 - low.0).max(high.1 - low.1);
    let mut best: Option<((isize, isize), isize)> = None;
    for r in 0..=reach {
        task.check()?;
        if best.is_some_and(|(_, d2)| d2 <= r * r) {
            break;
        }
        for (dx, dy) in ring(r) {
            let at = (start.0 + dx, start.1 + dy);
            let inside = (low.0..=high.0).contains(&at.0) && (low.1..=high.1).contains(&at.1);
            let d2 = (at.0 - start.0).pow(2) + (at.1 - start.1).pow(2);
            if inside
                && best.is_none_or(|(_, best_d2)| d2 < best_d2)
                && !plate.hits(part, at.0, at.1)
            {
                best = Some((at, d2));
            }
        }
    }
    Ok(best.map(|(at, _)| at))
}

/// The offsets on the square ring of Chebyshev radius `r` about a cell.
fn ring(r: isize) -> Box<dyn Iterator<Item = (isize, isize)>> {
    if r == 0 {
        return Box::new(std::iter::once((0, 0)));
    }
    let rows = (-r..=r).flat_map(move |dx| [(dx, -r), (dx, r)]);
    let sides = (-r + 1..r).flat_map(move |dy| [(-r, dy), (r, dy)]);
    Box::new(rows.chain(sides))
}
