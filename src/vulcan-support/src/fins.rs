// SPDX-License-Identifier: AGPL-3.0-only
//! Fins: upright walls under the overhanging surfaces of a model. [`lay`] says where on each
//! surface a fin should run, and [`stretches`] which parts of such a line a wall can stand under.

use glam::{Vec2, Vec3};
use vulcan_task::{Cancelled, TaskContext};

use crate::find::Sheet;
use crate::groups::SupportType;
use crate::placed::Placed;

mod band;
mod lay;
mod ways;

#[cfg(test)]
mod tests;

/// The room left free between two walls, at an opening and between the end of a wall and the
/// model, millimetres, so that resin can be washed out. No print has tested it.
pub const CHANNEL_MM: f32 = 2.0;

/// The longest piece of a fin, millimetres: the longest single arc of support-fins.
pub const LONGEST_PIECE_MM: f32 = 30.0;

/// The shortest piece of a fin a rule makes, millimetres, as in support-fins.
pub const SHORTEST_PIECE_MM: f32 = 6.0;

/// The shortest piece of a fin drawn by hand, millimetres: the shortest drawn wall of
/// support-fins.
pub const SHORTEST_DRAWN_MM: f32 = 2.0;

/// Where a fin should run, on a surface.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The surface, as an index into the sheets the lines were laid for.
    pub sheet: usize,
    /// The line, millimetres in plate coordinates, its points at most 0.5 mm apart. A line that
    /// goes all the way round ends where it begins.
    pub points: Vec<Vec3>,
}

/// The kind of a surface, which decides what lines it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Too small for a fin.
    Small,
    /// Long and at most 10 mm wide: one line along its middle.
    Strip,
    /// Everything else: rows that run downhill.
    Rows,
}

/// The kind of `sheet`.
pub fn kind(sheet: &Sheet) -> Kind {
    lay::Patch::of(sheet).shape().kind
}

/// The lines of the fins under `sheets`, the rows `spacing_mm` apart, those of larger surfaces
/// first. A surface that is too small gets none.
pub fn lay(sheets: &[Sheet], spacing_mm: f32, task: &TaskContext) -> Result<Vec<Line>, Cancelled> {
    lay::lines(sheets, spacing_mm, task)
}

/// A straight round part of a support that stands already.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stick {
    /// One end of its middle, millimetres.
    pub from: Vec3,
    /// The other end, millimetres.
    pub to: Vec3,
    /// Its radius, millimetres.
    pub radius_mm: f32,
}

/// A straight wall that stands already, as seen from above.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wall {
    /// One end of its middle, millimetres.
    pub from: Vec2,
    /// The other end, millimetres.
    pub to: Vec2,
    /// Half its thickness, millimetres.
    pub half_mm: f32,
}

/// The trunks and walls that stand already.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Busy {
    /// The trunks.
    pub sticks: Vec<Stick>,
    /// The walls.
    pub walls: Vec<Wall>,
}

/// A part of a line where a wall can stand.
#[derive(Debug, Clone, PartialEq)]
pub struct Stretch {
    /// Its top on the model's surface, millimetres in plate coordinates, the points at most 0.5 mm
    /// apart.
    pub points: Vec<Vec3>,
}

/// The parts of `line` under which a wall of the sizes `size` can stand on the plate beside what
/// is `busy`, each at least `shortest_mm` and at most [`LONGEST_PIECE_MM`] long, with openings of
/// [`CHANNEL_MM`] between them. A line that goes all the way round is never left closed.
pub fn stretches(
    line: &[Vec3],
    size: &SupportType,
    shortest_mm: f32,
    busy: &Busy,
    placed: &Placed<'_>,
) -> Vec<Stretch> {
    ways::stretches(line, size, shortest_mm, busy, placed)
}
