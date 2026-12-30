// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 gittrahan
// Translated from support-fins (MIT)
//! A few long lines for each surface, the way a person draws them by hand: rows that run downhill
//! at one spacing, one grid for surfaces above each other, and one line along the middle of a
//! strip.
//!
//! Source: `tracedWalls` of support-fins and its `layout`. Chosen because it lays long lines that
//! leave channels between them, where laying patch by patch scatters short walls at random angles.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use glam::{DVec2, Vec3};
use vulcan_geom::Buckets;
use vulcan_task::{Cancelled, TaskContext};

use super::{Kind, Line, band};
use crate::find::{SHEET_CELL_MM, Sheet};
use crate::rules::HELD_WITHIN;

/// A surface smaller than this gets no line, mm2.
const TINY_MM2: f64 = 12.0;

/// A long surface no wider than twice this is a strip, millimetres.
const BAND_HALF_MM: u32 = 5;

/// The mean slope, as a tangent, under which a surface counts as level.
const LEVEL: f64 = 0.05;

/// Below this share of the slopes adding up, the ways downhill cancel, as under a cone.
const COHERENT: f64 = 0.3;

/// Two surfaces share a grid when this share of the smaller one's cells lies over the other.
const GROUP_OVERLAP: f64 = 0.15;

/// The share of a strip's cells that may lie out of reach of its line: the corners of a bend.
const STRAY_SHARE: f64 = 0.1;

/// How far past its surface each end of a line runs, millimetres.
const OVERRUN_MM: f64 = 3.0;

/// How far in from an edge the line goes that holds the edge, millimetres.
const EDGE_INSET_MM: f64 = 1.0;

/// A step in height this high between two points of a line breaks it, millimetres.
pub(super) const JUMP_MM: f32 = 2.5;

/// A long strip of a surface that no line holds gets one of its own from this length, millimetres.
const SHORTEST_FINGER_MM: f64 = 15.0;

/// Cells this near in height to the lowest one are as low as it, millimetres.
const AS_LOW_MM: f32 = 0.1;

/// What a cell reaches to each side of its middle, millimetres.
const HALF_CELL_MM: f64 = 0.5 * SHEET_CELL_MM as f64;

/// A cell as its row and column, which orders a map row by row.
pub(super) type Key = (i32, i32);

/// The middle of a cell, millimetres.
pub(super) fn centre((row, column): Key) -> DVec2 {
    DVec2::new(f64::from(column) + 0.5, f64::from(row) + 0.5) * f64::from(SHEET_CELL_MM)
}

/// The cells of a surface, or of a part of one, each with its height.
pub(super) struct Patch {
    pub cells: BTreeMap<Key, f32>,
}

/// The kind of a patch and what it was told from.
pub(super) struct Shape {
    pub kind: Kind,
    /// The most cells from the edge to a cell inside, the edge counting as one.
    pub half_width: u32,
    /// Whether it is a strip that goes round a hole.
    pub holed: bool,
}

/// The four cells beside a cell.
fn beside((row, column): Key) -> [Key; 4] {
    [
        (row, column + 1),
        (row, column - 1),
        (row + 1, column),
        (row - 1, column),
    ]
}

impl Patch {
    pub fn of(sheet: &Sheet) -> Patch {
        let cells = sheet
            .heights_mm
            .iter()
            .enumerate()
            .filter(|(_, height)| height.is_finite())
            .map(|(at, &height)| {
                let row = sheet.first[1] + (at / sheet.width) as i32;
                let column = sheet.first[0] + (at % sheet.width) as i32;
                ((row, column), height)
            })
            .collect();
        Patch { cells }
    }

    fn area_mm2(&self) -> f64 {
        self.cells.len() as f64 * f64::from(SHEET_CELL_MM * SHEET_CELL_MM)
    }

    /// The height of the surface at `at`: that of the nearest cell at most two cells away.
    pub fn height_at(&self, at: DVec2) -> Option<f32> {
        let column = (at.x / f64::from(SHEET_CELL_MM)).floor() as i32;
        let row = (at.y / f64::from(SHEET_CELL_MM)).floor() as i32;
        (-2..=2)
            .flat_map(|dr: i32| (-2..=2).map(move |dc: i32| (dr, dc)))
            .filter_map(|(dr, dc)| {
                let height = self.cells.get(&(row + dr, column + dc))?;
                Some((dr * dr + dc * dc, *height))
            })
            .min_by_key(|&(far, _)| far)
            .map(|(_, height)| height)
    }

    pub fn shape(&self) -> Shape {
        let mut queue: VecDeque<Key> = self
            .cells
            .keys()
            .copied()
            .filter(|&key| {
                beside(key)
                    .iter()
                    .any(|next| !self.cells.contains_key(next))
            })
            .collect();
        let mut far: BTreeMap<Key, u32> = queue.iter().map(|&key| (key, 1)).collect();
        while let Some(key) = queue.pop_front() {
            let next_far = far[&key] + 1;
            for next in beside(key) {
                if self.cells.contains_key(&next) && !far.contains_key(&next) {
                    far.insert(next, next_far);
                    queue.push_back(next);
                }
            }
        }
        let half_width = far.values().copied().max().unwrap_or(0);
        let long = self.cells.len() > 12 * half_width as usize;
        // Counted from cell to cell, the edge of a strip turned on the plate is farther from its
        // middle than the strip is wide, so a straight strip is also known by its own width.
        let narrow = half_width <= BAND_HALF_MM
            || straight_strip(self)
                .is_some_and(|(_, width)| width <= f64::from(2 * BAND_HALF_MM) + HALF_CELL_MM);
        let kind = if self.area_mm2() < TINY_MM2 {
            Kind::Small
        } else if narrow && long {
            Kind::Strip
        } else {
            Kind::Rows
        };
        Shape {
            kind,
            half_width,
            holed: kind == Kind::Strip && self.holed(),
        }
    }

    /// Whether empty cells lie inside that the edge of the bounding box does not reach, more than
    /// a few stray ones.
    fn holed(&self) -> bool {
        let rows = self.cells.keys().map(|key| key.0);
        let columns = self.cells.keys().map(|key| key.1);
        let (Some(low_row), Some(high_row)) = (rows.clone().min(), rows.max()) else {
            return false;
        };
        let (Some(low_column), Some(high_column)) = (columns.clone().min(), columns.max()) else {
            return false;
        };
        let (rows, columns) = (low_row - 1..=high_row + 1, low_column - 1..=high_column + 1);
        let start = (*rows.start(), *columns.start());
        let mut seen = BTreeSet::from([start]);
        let mut queue = vec![start];
        while let Some(key) = queue.pop() {
            for next in beside(key) {
                let inside = rows.contains(&next.0) && columns.contains(&next.1);
                if inside && !self.cells.contains_key(&next) && seen.insert(next) {
                    queue.push(next);
                }
            }
        }
        let area = rows.count() * columns.count();
        area - self.cells.len() - seen.len() > 4 * BAND_HALF_MM as usize
    }

    /// The way downhill at `key`, as long as the slope is steep: the rise of the height over the
    /// cells beside it, turned round.
    fn downhill(&self, key: Key) -> DVec2 {
        let height = self.cells[&key];
        let near = |next: Key| {
            self.cells
                .get(&next)
                .copied()
                .filter(|other| (other - height).abs() <= JUMP_MM)
        };
        let slope = |before: Key, after: Key| {
            let (low, high) = (near(before), near(after));
            let steps = f32::from(u8::from(low.is_some()) + u8::from(high.is_some()));
            if steps == 0.0 {
                return 0.0;
            }
            let rise = high.unwrap_or(height) - low.unwrap_or(height);
            f64::from(rise / (steps * SHEET_CELL_MM))
        };
        let (row, column) = key;
        -DVec2::new(
            slope((row, column - 1), (row, column + 1)),
            slope((row - 1, column), (row + 1, column)),
        )
    }
}

/// The way the rows of `patches` run: downhill, or along the longer side where the surface is
/// level or its ways downhill cancel.
fn heading(patches: &[&Patch]) -> DVec2 {
    let (mut sum, mut steep, mut count) = (DVec2::ZERO, 0.0, 0usize);
    for patch in patches {
        for &key in patch.cells.keys() {
            let down = patch.downhill(key);
            sum += down;
            steep += down.length();
            count += 1;
        }
    }
    if steep / count as f64 >= LEVEL && sum.length() / steep >= COHERENT {
        return sum.normalize();
    }
    longer_side(patches.iter().flat_map(|patch| patch.cells.keys().copied())).1
}

/// The middle of `cells`, at least one, and the way their longer side runs: the principal axis of
/// their middles.
pub(super) fn longer_side(cells: impl Iterator<Item = Key> + Clone) -> (DVec2, DVec2) {
    let count = cells.clone().count();
    let middle = cells.clone().map(centre).sum::<DVec2>() / count as f64;
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for key in cells {
        let off = centre(key) - middle;
        xx += off.x * off.x;
        xy += off.x * off.y;
        yy += off.y * off.y;
    }
    (
        middle,
        DVec2::from_angle(0.5 * f64::atan2(2.0 * xy, xx - yy)),
    )
}

/// The ends of the middle of `patch` and the width it has on average, both millimetres, where its
/// cells make a straight strip: across its longer side they reach no farther than that width.
pub(super) fn straight_strip(patch: &Patch) -> Option<([DVec2; 2], f64)> {
    let (middle, way) = longer_side(patch.cells.keys().copied());
    let offs = || patch.cells.keys().map(|&key| centre(key) - middle);
    let [from, to] = ends(offs().map(|off| off.dot(way)));
    let [low, high] = ends(offs().map(|off| way.perp_dot(off)));
    let width = patch.area_mm2() / (to - from + 2.0 * HALF_CELL_MM);
    (high - low <= width + 2.0 * HALF_CELL_MM)
        .then_some(([middle + way * from, middle + way * to], width))
}

/// The least and most of `values`; the least is above the most when there is none.
fn ends(values: impl Iterator<Item = f64>) -> [f64; 2] {
    values.fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], value| {
        [low.min(value), high.max(value)]
    })
}

/// The places across `across` of the lowest cells of `patches`.
fn lows(patches: &[&Patch], across: DVec2) -> Vec<f64> {
    let cells = || patches.iter().flat_map(|patch| &patch.cells);
    let lowest = cells().fold(f32::INFINITY, |low, (_, &height)| low.min(height));
    cells()
        .filter(|&(_, &height)| height <= lowest + AS_LOW_MM)
        .map(|(&key, _)| centre(key).dot(across))
        .collect()
}

/// The rows of one group of surfaces: where each row lies, counted across the heading.
struct Grid {
    /// The way the rows run.
    along: DVec2,
    /// The place of one row.
    first: f64,
    spacing: f64,
}

impl Grid {
    /// As many rows as the width of `patches` takes, evenly about its middle, moved as little as
    /// makes one of them go through a lowest cell.
    fn of(patches: &[&Patch], spacing: f64) -> Grid {
        let along = heading(patches);
        let across = along.perp();
        let [low, high] = ends(
            patches
                .iter()
                .flat_map(|patch| patch.cells.keys())
                .map(|&key| centre(key).dot(across)),
        );
        let width = high - low + 2.0 * HALF_CELL_MM;
        let count = (width / spacing - 1e-3).ceil().max(1.0);
        let first = f64::midpoint(low, high) - (count - 1.0) * spacing / 2.0;
        let shift = lows(patches, across)
            .into_iter()
            .map(|at| {
                let off = at - first;
                off - (off / spacing).round().clamp(0.0, count - 1.0) * spacing
            })
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .filter(|shift| shift.abs() > HALF_CELL_MM)
            .unwrap_or(0.0);
        Grid {
            along,
            first: first + shift,
            spacing,
        }
    }

    /// Where the rows of `patch` lie, the one through its lowest place first.
    fn rows(&self, patch: &Patch) -> Vec<f64> {
        let across = self.along.perp();
        let [low, high] = ends(patch.cells.keys().map(|&key| centre(key).dot(across)));
        // A row on the very edge stands half on nothing.
        let inside = |row: f64| row.clamp(low, high);
        let from = ((low - HALF_CELL_MM - self.first) / self.spacing).ceil() as i64;
        let to = ((high + HALF_CELL_MM - self.first) / self.spacing).floor() as i64;
        let mut rows: Vec<f64> = (from..=to)
            .map(|at| inside(self.first + at as f64 * self.spacing))
            .collect();
        let lows = lows(&[patch], across);
        let through = |row: f64| lows.iter().any(|at| (at - row).abs() <= HALF_CELL_MM);
        if !rows.iter().any(|&row| through(row)) {
            let middle = f64::midpoint(low, high);
            let nearest = lows
                .iter()
                .min_by(|a, b| (*a - middle).abs().total_cmp(&(*b - middle).abs()));
            rows.extend(nearest.copied());
        }
        // One more along an edge that would hang too far out.
        let inset = EDGE_INSET_MM.min(self.spacing / 2.0);
        let reach = f64::from(HELD_WITHIN) * self.spacing;
        for (edge, row) in [
            (low - HALF_CELL_MM, low - HALF_CELL_MM + inset),
            (high + HALF_CELL_MM, high + HALF_CELL_MM - inset),
        ] {
            if rows.iter().all(|other| (other - edge).abs() > reach) {
                rows.push(inside(row));
            }
        }
        rows.sort_by_key(|&row| !through(row));
        rows
    }
}

/// The root of `at` in the union-find forest `parents`.
fn root(parents: &mut [usize], mut at: usize) -> usize {
    while parents[at] != at {
        parents[at] = parents[parents[at]];
        at = parents[at];
    }
    at
}

/// The groups of `patches` that lie over each other enough to share a grid, each in the order of
/// its members.
fn groups(patches: &[(usize, Patch)]) -> Vec<Vec<usize>> {
    let mut owners: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
    for (at, (_, patch)) in patches.iter().enumerate() {
        for &key in patch.cells.keys() {
            owners.entry(key).or_default().push(at);
        }
    }
    let mut shared: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for over in owners.values() {
        for (at, &a) in over.iter().enumerate() {
            for &b in &over[at + 1..] {
                *shared.entry((a, b)).or_default() += 1;
            }
        }
    }
    let mut parents: Vec<usize> = (0..patches.len()).collect();
    for ((a, b), cells) in shared {
        let smaller = patches[a].1.cells.len().min(patches[b].1.cells.len());
        if cells as f64 >= GROUP_OVERLAP * smaller as f64 {
            let (a, b) = (root(&mut parents, a), root(&mut parents, b));
            parents[b] = a;
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for at in 0..patches.len() {
        groups.entry(root(&mut parents, at)).or_default().push(at);
    }
    groups.into_values().collect()
}

/// The parts of the path `at`, `length` mm long, that stay on `patch`, in steps of at most 0.5 mm.
pub(super) fn run(patch: &Patch, length: f64, at: impl Fn(f64) -> DVec2) -> Vec<Vec<Vec3>> {
    let steps = (length * 2.0).ceil().max(1.0) as usize;
    let mut runs = Vec::new();
    let mut current: Vec<Vec3> = Vec::new();
    for step in 0..=steps {
        let point = at(length * step as f64 / steps as f64);
        let next = patch
            .height_at(point)
            .map(|height| point.as_vec2().extend(height));
        let broken = match (current.last(), next) {
            (Some(last), Some(next)) => (next.z - last.z).abs() > JUMP_MM,
            (_, next) => next.is_none(),
        };
        if broken {
            runs.push(std::mem::take(&mut current));
        }
        current.extend(next);
    }
    runs.push(current);
    runs.retain(|run| run.len() > 1);
    runs
}

/// The lines of the row at `row` across the grid.
fn row_lines(patch: &Patch, grid: &Grid, row: f64) -> Vec<Vec<Vec3>> {
    let (along, across) = (grid.along, grid.along.perp());
    let [from, to] = ends(
        patch
            .cells
            .keys()
            .map(|&key| centre(key))
            .filter(|at| (at.dot(across) - row).abs() < 1.5)
            .map(|at| at.dot(along)),
    );
    if from > to {
        return Vec::new();
    }
    let (from, to) = (from - OVERRUN_MM, to + OVERRUN_MM);
    run(patch, to - from, |far| along * (from + far) + across * row)
}

/// The points of `lines`, sorted into buckets of `reach`.
fn buckets<'a>(lines: impl Iterator<Item = &'a Vec<Vec3>>, reach: f32) -> Buckets<Vec3> {
    let mut laid = Buckets::new(reach);
    for &point in lines.flatten() {
        laid.insert(point.truncate(), point);
    }
    laid
}

/// The cells of `patch` that no point of `laid` comes within `reach` of.
fn bare<'a>(
    patch: &'a Patch,
    laid: &'a Buckets<Vec3>,
    reach: f32,
) -> impl Iterator<Item = (Key, f32)> + 'a {
    patch
        .cells
        .iter()
        .map(|(&key, &height)| (key, height))
        .filter(move |&(key, height)| {
            let at = centre(key).as_vec2().extend(height);
            !laid
                .around(at.truncate())
                .any(|point| point.distance_squared(at) <= reach * reach)
        })
}

/// The lines along the long strips of `patch` that none of `laid` comes within `reach` of.
fn fingers(patch: &Patch, laid: &Buckets<Vec3>, reach: f32) -> Vec<Vec<Vec3>> {
    let mut bare: BTreeMap<Key, f32> = bare(patch, laid, reach).collect();
    let mut found = Vec::new();
    while let Some((key, height)) = bare.pop_first() {
        let mut part = Patch {
            cells: BTreeMap::from([(key, height)]),
        };
        let mut queue = vec![key];
        while let Some((row, column)) = queue.pop() {
            for next_row in row - 1..=row + 1 {
                for next_column in column - 1..=column + 1 {
                    let next = (next_row, next_column);
                    if let Some(height) = bare.remove(&next) {
                        part.cells.insert(next, height);
                        queue.push(next);
                    }
                }
            }
        }
        let shape = part.shape();
        if shape.kind == Kind::Strip {
            found.extend(band::lines(&part, &shape, SHORTEST_FINGER_MM));
        }
    }
    found
}

/// `points` as lines under sheet `sheet`.
fn of_sheet(sheet: usize, points: Vec<Vec<Vec3>>) -> impl Iterator<Item = Line> {
    points.into_iter().map(move |points| Line { sheet, points })
}

pub(super) fn lines(
    sheets: &[Sheet],
    spacing_mm: f32,
    task: &TaskContext,
) -> Result<Vec<Line>, Cancelled> {
    let mut patches: Vec<(usize, Patch)> = sheets.iter().map(Patch::of).enumerate().collect();
    // The larger surfaces come first, so that their walls stand before others ask for room.
    patches.sort_by_key(|(_, patch)| std::cmp::Reverse(patch.cells.len()));
    let reach = HELD_WITHIN * spacing_mm;
    let (mut areas, mut strips) = (Vec::new(), Vec::new());
    for (sheet, patch) in patches {
        task.check()?;
        let shape = patch.shape();
        match shape.kind {
            Kind::Small => {}
            Kind::Strip => {
                let along = band::lines(&patch, &shape, 0.0);
                // A strip that one line down its middle cannot hold gets rows. A ring has no side
                // for rows to run along.
                let held = shape.holed
                    || bare(&patch, &buckets(along.iter(), reach), reach).count() as f64
                        <= STRAY_SHARE * patch.cells.len() as f64;
                if held {
                    strips.push((sheet, along));
                } else {
                    areas.push((sheet, patch));
                }
            }
            Kind::Rows => areas.push((sheet, patch)),
        }
    }

    let mut lines = Vec::new();
    for group in groups(&areas) {
        task.check()?;
        let members: Vec<&Patch> = group.iter().map(|&at| &areas[at].1).collect();
        let grid = Grid::of(&members, f64::from(spacing_mm));
        for &at in &group {
            task.check()?;
            let (sheet, patch) = &areas[at];
            for row in grid.rows(patch) {
                lines.extend(of_sheet(*sheet, row_lines(patch, &grid, row)));
            }
        }
    }
    for (sheet, along) in strips {
        lines.extend(of_sheet(sheet, along));
    }

    let laid = buckets(lines.iter().map(|line| &line.points), reach);
    for (sheet, patch) in &areas {
        task.check()?;
        lines.extend(of_sheet(*sheet, fingers(patch, &laid, reach)));
    }
    Ok(lines)
}
