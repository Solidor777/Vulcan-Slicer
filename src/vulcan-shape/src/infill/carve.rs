// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Cutting a pattern to its cavity, and opening the walls between cells.

use std::f64::consts::PI;

use glam::{DVec2, DVec3};
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Box3, Mesh};
use vulcan_task::TaskContext;

use super::{InfillPattern, InfillSettings, Wall, grid, grown, hive, prism, scaffold, segments};
use crate::ShapeError;
use crate::distance::DistanceGrid;
use crate::solid::Solid;

/// How far the pattern reaches into the wall around the cavity, mm, so that the two are one body.
const OVERLAP_MM: f64 = 0.1;

/// The cell of the grid the larger cavity is drawn from, mm. The surface lies within half a cell
/// of its distance, which is less than [`OVERLAP_MM`], so the pattern ends inside the wall, where
/// nobody sees how exact its end is. A finer cell would only cost time.
const CELL_MM: f64 = 0.15;

/// The width of an opening between two cells, the height of its top over the floor, and the
/// spacing of the rows of openings above the first, as shares of the cell. Openings 0.4 wide leave
/// a post of wall at every junction, and rows 1.25 apart leave wall between them.
pub(super) const HOLE_SHARE: f64 = 0.4;
const HOLE_TOP_SHARE: f64 = 0.8;
pub(super) const ROW_SPACING_SHARE: f64 = 1.25;

/// The upright lines along a wall that are looked at for where the cavity lies under it.
const SAMPLES: u32 = 16;

/// The pattern in the cavity `upright`, which faces into its space and has +Z up, as a closed mesh
/// of one or more shells.
pub(super) fn carved(
    upright: &Mesh,
    bounds: &Box3,
    settings: &InfillSettings,
    task: &TaskContext,
) -> Result<Mesh, ShapeError> {
    let (cell, wall) = (settings.cell_mm, settings.wall_mm());
    let around = grown(bounds, cell + wall);
    let pattern = match settings.pattern {
        InfillPattern::Struts => Solid::of(0, &[&scaffold::struts(cell, wall, &around)], task)?,
        InfillPattern::Honeycomb | InfillPattern::Grid => {
            let (mut voids, walls) = match settings.pattern {
                InfillPattern::Grid => grid::cells(cell, wall, &around),
                _ => hive::cells(cell, wall, &around),
            };
            openings(&mut voids, &walls, upright, bounds, settings, task)?;
            let mut block = Mesh::default();
            let (low, high) = (around.min, around.max);
            let ring = [
                low,
                DVec3::new(high.x, low.y, low.z),
                DVec3::new(high.x, high.y, low.z),
                DVec3::new(low.x, high.y, low.z),
            ];
            prism(&mut block, &ring, DVec3::Z * (high.z - low.z));
            let voids = Solid::of(0, &[&voids], task)?;
            Solid::of_closed(0, &block, task)?.subtract(&voids, task)?
        }
    };
    let cavity = larger_cavity(upright, task)?;
    Ok(pattern.intersect(&cavity, task)?.mesh().0)
}

/// The solid of the cavity made larger by [`OVERLAP_MM`].
fn larger_cavity(upright: &Mesh, task: &TaskContext) -> Result<Solid, ShapeError> {
    let mut outward = upright.clone();
    for face in &mut outward.faces {
        face.swap(1, 2);
    }
    let grid = DistanceGrid::of(&[&outward], DVec3::ONE, CELL_MM, OVERLAP_MM, task)?;
    Solid::of_closed(0, &grid.surface(OVERLAP_MM, task)?, task)
}

/// Adds to `voids` the openings through `walls`.
///
/// The first opening of a wall starts under the floor, which is where the cavity begins under that
/// wall, so that no resin stands behind a sill. It has a round top, which prints without a
/// support. Round openings follow in rows above. A wall that the cavity holds only a part of is
/// opened within that part, so that no piece of a cell is shut off at the side of the cavity.
fn openings(
    voids: &mut Mesh,
    walls: &[Wall],
    upright: &Mesh,
    bounds: &Box3,
    settings: &InfillSettings,
    task: &TaskContext,
) -> Result<(), ShapeError> {
    let tree = SurfaceTree::new(upright, task)?;
    let (cell, thick, clear) = (settings.cell_mm, settings.wall_mm(), settings.opening_mm());
    let length = settings.side_mm();
    let step = length / f64::from(SAMPLES);
    // An opening reaches a quarter of a cell's width into the cells on both sides, so that none of
    // its ends lies on the face of a wall.
    let half_depth = thick / 2.0 + clear / 4.0;
    for wall in walls {
        task.check()?;
        let along = wall.normal.perp();
        // Where along the wall the cavity lies under it, and the floors there.
        let under: Vec<(f64, Vec<f64>)> = (0..SAMPLES)
            .filter_map(|sample| {
                let offset = step * (f64::from(sample) + 0.5) - length / 2.0;
                let floors = floors(&tree, upright, bounds, wall.middle + along * offset);
                (!floors.is_empty()).then_some((offset, floors))
            })
            .collect();
        let (Some(first), Some(last)) = (under.first(), under.last()) else {
            continue;
        };
        // The cavity's edge lies less than a step beyond the outermost line that meets it.
        let from = (first.0 - step).max(-length / 2.0);
        let to = (last.0 + step).min(length / 2.0);
        let radius = (cell * HOLE_SHARE).min(to - from) / 2.0;
        // The middle of the wall, or as near to it as the part in the cavity allows.
        let offset = 0.0_f64.max(from + radius).min(to - radius);
        let Some((_, floors)) = under
            .iter()
            .min_by(|a, b| (a.0 - offset).abs().total_cmp(&(b.0 - offset).abs()))
        else {
            continue;
        };

        let half = segments(radius).div_ceil(2);
        let middle = wall.middle + along * offset - wall.normal * half_depth;
        let across = along.extend(0.0);
        let through = (wall.normal * (2.0 * half_depth)).extend(0.0);
        // The point of the round outline about the height `z`, `turn` half sides round from level.
        let arc = |z: f64, turn: u32| {
            let (sin, cos) = (PI * f64::from(turn) / f64::from(half)).sin_cos();
            middle.extend(z) + across * (radius * cos) + DVec3::Z * (radius * sin)
        };

        for &floor in floors {
            let bottom = middle.extend(floor - cell);
            let centre = floor + cell * HOLE_TOP_SHARE - radius;
            let mut ring = vec![bottom - across * radius, bottom + across * radius];
            ring.extend((0..=half).map(|i| arc(centre, i)));
            prism(voids, &ring, through);
        }

        let spacing = cell * ROW_SPACING_SHARE;
        let mut z = bounds.min.z + cell * (HOLE_TOP_SHARE - HOLE_SHARE / 2.0) + spacing;
        while z - radius < bounds.max.z {
            let ring: Vec<DVec3> = (0..2 * half).map(|i| arc(z, i)).collect();
            prism(voids, &ring, through);
            z += spacing;
        }
    }
    Ok(())
}

/// The heights at which the upright line through `at` enters the cavity, from the lowest.
fn floors(tree: &SurfaceTree, upright: &Mesh, bounds: &Box3, at: DVec2) -> Vec<f64> {
    /// How far past a hit the line is taken up again, mm.
    const PAST_MM: f64 = 1e-3;
    let mut found = Vec::new();
    if at.cmplt(bounds.min.truncate()).any() || at.cmpgt(bounds.max.truncate()).any() {
        return found;
    }
    let top = bounds.max.z + 1.0;
    let mut z = bounds.min.z - 1.0;
    while let Some(hit) = tree.first_hit(upright, at.extend(z), DVec3::Z, top - z) {
        // The cavity faces into its space, so a floor faces up.
        if hit.normal.z > 0.0 {
            found.push(hit.at.z);
        }
        z = hit.at.z + PAST_MM;
    }
    found
}
