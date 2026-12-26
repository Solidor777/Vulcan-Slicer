// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The patterns that stand in a cavity: honeycomb and grid cells, or struts, cut to the cavity.

use std::f64::consts::PI;

use glam::{DQuat, DVec2, DVec3};
use vulcan_geom::{Box3, Mesh};
use vulcan_task::TaskContext;

use crate::ShapeError;

mod carve;
mod grid;
mod hive;
mod scaffold;
#[cfg(test)]
mod tests;

vulcan_prof::group!(INFILL, "infill");

/// The thinnest wall or strut of a pattern, mm.
const LEAST_WALL_MM: f64 = 0.4;

/// Which pattern stands in a cavity. All three leave every cell joined to the next, so that resin
/// can leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfillPattern {
    /// Hexagonal cells standing upright, with openings through the walls between them.
    Honeycomb,
    /// Square cells standing upright, with openings through the walls between them.
    Grid,
    /// Struts along the edges of a cubic lattice stood on a corner, so that none is level.
    Struts,
}

/// What fills a cavity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InfillSettings {
    /// The pattern.
    pub pattern: InfillPattern,
    /// The size of one cell, mm: across a hexagon's corners for a honeycomb, a square's side for
    /// a grid, the cube's edge for struts.
    pub cell_mm: f64,
    /// The share of the space the pattern fills, from 0 to 1.
    pub amount: f64,
}

impl InfillSettings {
    /// The width of one cell between two of its walls, mm.
    fn opening_mm(&self) -> f64 {
        match self.pattern {
            InfillPattern::Honeycomb => self.cell_mm * 3.0_f64.sqrt() / 2.0,
            InfillPattern::Grid | InfillPattern::Struts => self.cell_mm,
        }
    }

    /// The length of a wall between two junctions, mm, for cells with walls.
    fn side_mm(&self) -> f64 {
        match self.pattern {
            InfillPattern::Honeycomb => self.cell_mm / 2.0,
            InfillPattern::Grid | InfillPattern::Struts => self.cell_mm,
        }
    }

    /// How thick the pattern stands, mm: the wall between two cells, or the side of a strut. Both
    /// are sized so that the pattern fills `amount` of the space.
    ///
    /// For walls: walls `t` thick round cells `a` wide fill `t(2a + t) / (a + t)²` of a level cut,
    /// squares and hexagons alike. The openings take the share `k` of each wall's face, one round
    /// opening on a face a side long and one row high. Over the walls of one cell that is
    /// `2akt / (a + t)²` of the cut, which leaves `d = t(2a(1 - k) + t) / (a + t)²`. So
    /// `(1 - d)t² + 2a(1 - k - d)t - da² = 0`, and with `b = 1 - k - d` its positive root is
    /// `t = a(√(b² + d(1 - d)) - b) / (1 - d)`. The lowest opening reaches down to the floor and
    /// takes more than the others, so a low cavity gets a little less than `amount`.
    fn wall_mm(&self) -> f64 {
        let wall = match self.pattern {
            InfillPattern::Struts => self.cell_mm * scaffold::strut_share(self.amount),
            InfillPattern::Honeycomb | InfillPattern::Grid => {
                let radius = self.cell_mm * carve::HOLE_SHARE / 2.0;
                let row = self.cell_mm * carve::ROW_SPACING_SHARE;
                let cut = PI * radius * radius / (self.side_mm() * row);
                let d = self.amount;
                let b = 1.0 - cut - d;
                self.opening_mm() * ((b * b + d * (1.0 - d)).sqrt() - b) / (1.0 - d)
            }
        };
        wall.max(LEAST_WALL_MM)
    }
}

/// A wall between two cells of an upright pattern.
struct Wall {
    /// The middle of the wall on the level plane, mm.
    middle: DVec2,
    /// The unit direction through the wall.
    normal: DVec2,
}

/// The pattern `settings` ask for in the space `cavity` bounds, in the coordinates of `cavity`.
///
/// The mesh is closed and may have several shells: a stretch of the pattern that the cavity's
/// surface cuts off from the rest is a shell of its own. Every shell reaches 0.1 mm into the wall
/// around the cavity, so each is joined to the model.
///
/// `cavity` is closed, faces into the space and is in imported coordinates. `size` turns them into
/// millimetres, axis by axis, and `up` is the upward direction of the plate in imported coordinates
/// times `size`, of length 1: cells stand along it.
pub fn infill(
    cavity: &Mesh,
    size: DVec3,
    up: DVec3,
    settings: &InfillSettings,
    task: &TaskContext,
) -> Result<Mesh, ShapeError> {
    vulcan_prof::scope!(INFILL, "shape.infill");
    task.check()?;
    // The pattern is built where up is +Z.
    let turn = DQuat::from_rotation_arc(up, DVec3::Z);
    let mut upright = cavity.clone();
    for corner in &mut upright.vertices {
        *corner = (turn * (corner.as_dvec3() * size)).as_vec3();
    }
    let Some(bounds) = upright.bounds() else {
        return Ok(Mesh::default());
    };
    let mut mesh = carve::carved(&upright, &bounds, settings, task)?;
    let back = turn.inverse();
    for corner in &mut mesh.vertices {
        *corner = ((back * corner.as_dvec3()) / size).as_vec3();
    }
    Ok(mesh)
}

/// Adds to `mesh` the convex prism from `ring` to `ring` moved by `along`. The corners of `ring` go
/// round counterclockwise as seen against `along`.
fn prism(mesh: &mut Mesh, ring: &[DVec3], along: DVec3) {
    let base = mesh.vertices.len() as u32;
    let n = ring.len() as u32;
    let corners = [DVec3::ZERO, along]
        .into_iter()
        .flat_map(|end| ring.iter().map(move |&at| (at + end).as_vec3()));
    mesh.vertices.extend(corners);
    let caps = (1..n - 1).flat_map(|i| [[0, i + 1, i], [n, n + i, n + i + 1]]);
    let sides = (0..n).flat_map(|i| {
        let j = (i + 1) % n;
        [[i, j, n + j], [i, n + j, n + i]]
    });
    let faces = caps
        .chain(sides)
        .map(|face| face.map(|corner| base + corner));
    mesh.faces.extend(faces);
}

/// The sides of a circle of `radius` millimetres that sags no more than 0.02 mm off the true one:
/// about a pixel of the finest printer, inside a cavity nobody sees.
fn segments(radius: f64) -> u32 {
    const SAG_MM: f64 = 0.02;
    let half_side = (1.0 - SAG_MM / radius).max(0.0).acos();
    ((PI / half_side).ceil() as u32).max(8)
}

/// The box `bounds` grown by `by` on every side.
fn grown(bounds: &Box3, by: f64) -> Box3 {
    Box3 {
        min: bounds.min - DVec3::splat(by),
        max: bounds.max + DVec3::splat(by),
    }
}
