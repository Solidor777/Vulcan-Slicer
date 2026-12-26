// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Cutting a pattern to its cavity, and opening the walls between cells.

use std::f64::consts::PI;

use glam::{DVec2, DVec3};
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Box3, Mesh};
use vulcan_task::TaskContext;

use super::lattice::{self, Layout};
use super::{InfillPattern, InfillSettings, grid, grown, hive, scaffold, segments};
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

/// How far from the ends of its wall an opening stays, mm.
const END_MM: f64 = 0.01;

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
        InfillPattern::Struts => scaffold::struts(cell, wall, &around),
        InfillPattern::Honeycomb | InfillPattern::Grid => {
            let layout = match settings.pattern {
                InfillPattern::Grid => grid::layout(cell, wall, &around),
                _ => hive::layout(cell, wall, &around),
            };
            let holes = openings(&layout, upright, bounds, settings, task)?;
            lattice::mesh(&layout, [around.min.z, around.max.z], &holes, task)?
        }
    };
    let pattern = Solid::of_closed(0, &pattern, task)?;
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

/// For each wall of `layout`, the outlines of its openings: how far along the wall from its middle,
/// and how high.
///
/// The first opening of a wall starts under the floor, which is where the cavity begins under that
/// wall, so that no resin stands behind a sill. It has a round top, which prints without a
/// support. Round openings follow in rows above. A wall that the cavity holds only a part of is
/// opened within that part, so that no piece of a cell is shut off at the side of the cavity.
fn openings(
    layout: &Layout,
    upright: &Mesh,
    bounds: &Box3,
    settings: &InfillSettings,
    task: &TaskContext,
) -> Result<Vec<Vec<Vec<[f64; 2]>>>, ShapeError> {
    let tree = SurfaceTree::new(upright, task)?;
    let cell = settings.cell_mm;
    let length = settings.side_mm();
    let step = length / f64::from(SAMPLES);
    // An opening stays this far inside the ends of its wall, so that the ends stay whole.
    let reach = length / 2.0 - END_MM;
    let mut holes = Vec::with_capacity(layout.walls.len());
    for wall in &layout.walls {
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
        let mut outlines: Vec<Vec<[f64; 2]>> = Vec::new();
        if let (Some(first), Some(last)) = (under.first(), under.last()) {
            // The cavity's edge lies less than a step beyond the outermost line that meets it.
            let from = (first.0 - step).max(-reach);
            let to = (last.0 + step).min(reach);
            let radius = (cell * HOLE_SHARE).min(to - from) / 2.0;
            // The middle of the wall, or as near to it as the part in the cavity allows.
            let offset = 0.0_f64.max(from + radius).min(to - radius);
            let half = segments(radius).div_ceil(2);
            // The point of the round outline about the height `z`, `turn` half sides from level.
            let arc = |z: f64, turn: u32| {
                let (sin, cos) = (PI * f64::from(turn) / f64::from(half)).sin_cos();
                [offset + radius * cos, z + radius * sin]
            };

            let nearest = under
                .iter()
                .min_by(|a, b| (a.0 - offset).abs().total_cmp(&(b.0 - offset).abs()));
            for &floor in nearest.map_or(&[][..], |(_, floors)| floors) {
                let bottom = floor - cell;
                let centre = floor + cell * HOLE_TOP_SHARE - radius;
                let mut ring = vec![[offset - radius, bottom], [offset + radius, bottom]];
                ring.extend((0..=half).map(|i| arc(centre, i)));
                outlines.push(ring);
            }

            let spacing = cell * ROW_SPACING_SHARE;
            let mut z = bounds.min.z + cell * (HOLE_TOP_SHARE - HOLE_SHARE / 2.0) + spacing;
            while z - radius < bounds.max.z {
                outlines.push((0..2 * half).map(|i| arc(z, i)).collect());
                z += spacing;
            }
        }
        holes.push(outlines);
    }
    Ok(holes)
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
