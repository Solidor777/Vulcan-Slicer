// SPDX-License-Identifier: AGPL-3.0-only
//! Fins: upright walls under the overhanging surfaces of a model. [`lay()`] says where on each
//! surface a fin should run, and [`stretches`] which parts of such a line a wall can stand under.

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use vulcan_geom::{Mesh, Spot};
use vulcan_task::{Cancelled, TaskContext};

use crate::find::Sheet;
use crate::groups::{Group, SupportType};
use crate::mesher::{append, trunk_radius_at_mm};
use crate::placed::{Obstacle, Placed};
use crate::profile::SupportProfile;
use crate::set::{Base, Maker, Raft, SupportSet};

mod band;
mod contact;
mod foot;
mod lay;
mod straight;
mod tines;
mod wall;
mod ways;

pub use straight::straight;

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

/// A straight wall that stands already, or the strip under one, as seen from above.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wall {
    /// One end of its middle, millimetres.
    pub from: Vec2,
    /// The other end, millimetres.
    pub to: Vec2,
    /// Half its width, millimetres.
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

/// What a new fin of `set` keeps away from: a stick for every strut and trunk of its trees and the
/// walls at the foot of its fins.
pub fn busy(set: &SupportSet) -> Busy {
    let profiles: Vec<SupportProfile> = set
        .groups
        .iter()
        .map(|group| SupportProfile::of(group, &set.base))
        .collect();
    let mut busy = Busy::default();
    for tree in &set.trees {
        let nodes = tree.nodes();
        busy.sticks
            .extend(tree.struts().map(|(child, parent)| Stick {
                from: nodes[child].position,
                to: nodes[parent].position,
                radius_mm: nodes[child].radius_mm.max(nodes[parent].radius_mm),
            }));
        let (root, base) = (tree.root(), tree.landing().base);
        let profile = &profiles[usize::from(tree.group())];
        busy.sticks.push(Stick {
            from: root.position,
            to: base,
            radius_mm: trunk_radius_at_mm(tree, profile, base.z),
        });
    }
    busy.walls = set.fins.iter().flat_map(footprint).collect();
    busy
}

/// The fins of `set` as walls that free room is kept from, or `None` when it has no fins.
pub fn walls(set: &SupportSet, task: &TaskContext) -> Result<Option<Obstacle>, Cancelled> {
    if set.fins.is_empty() {
        return Ok(None);
    }
    let mut mesh = Mesh::default();
    for fin in &set.fins {
        task.check()?;
        let group = &set.groups[usize::from(fin.group)];
        // The strips are left out: they may merge with what stands on the plate.
        append(&mut mesh, &raised(fin, group, &set.base));
    }
    Obstacle::new(mesh, task).map(Some)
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

/// A fin: an upright wall under an overhang of the model. Its edge is its top, its line its
/// middle seen from above.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fin {
    /// The places on the model that name the fin, the first and the last point of its line, in
    /// imported coordinates.
    pub ends: [Spot; 2],
    /// What put it there.
    pub maker: Maker,
    /// The group whose sizes it is built to.
    pub group: u16,
    /// The parts of it between its openings.
    pub pieces: Vec<Piece>,
    /// How much of its line has no wall, beyond the openings every long fin has, millimetres.
    pub missing_mm: f32,
}

/// A part of a fin between two openings. Lengths are millimetres in the coordinates of the
/// supports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    /// Its edge, from one end to the other.
    pub stations: Vec<Station>,
    /// Where the middle of each tine meets the model; none when the edge joins the model itself.
    pub tines: Vec<Vec3>,
    /// How thick the wall is at the height of the plate, the most it is anywhere.
    pub foot_mm: f32,
}

/// A place along the edge of a fin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Station {
    /// The model's surface over the left and the right side of the edge.
    pub sides: [Vec3; 2],
    /// The middle of the edge itself.
    pub top: Vec3,
}

impl Fin {
    /// The same fin with its pieces put through `matrix`. The ends stay as they are, being in
    /// imported coordinates.
    pub(crate) fn moved(&self, matrix: Mat4) -> Fin {
        let at = |point: Vec3| matrix.transform_point3(point);
        let mut fin = self.clone();
        for piece in &mut fin.pieces {
            for station in &mut piece.stations {
                station.sides = station.sides.map(at);
                station.top = at(station.top);
            }
            for tine in &mut piece.tines {
                *tine = at(*tine);
            }
        }
        fin
    }
}

/// The fin along `line`, millimetres in plate coordinates, built to the sizes of the group
/// numbered `group.0`: its pieces are the parts of [`stretches`] that a wall with its edge, and
/// its tines if it has them, can be made on, each at least `shortest_mm` long. `None` when there
/// is no such part.
pub fn build(
    line: &[Vec3],
    ends: [Spot; 2],
    maker: Maker,
    (group, built_to): (u16, &Group),
    shortest_mm: f32,
    busy: &Busy,
    placed: &Placed<'_>,
) -> Option<Fin> {
    let size = &built_to.size;
    // The rows of a rule are spaced for what a fin holds to each side, so along a row its tines
    // stand no farther apart than that. A fin drawn by hand has no rows.
    let apart_mm = match maker {
        Maker::Rule { .. } => size.tine_distance_mm.min(built_to.spacing_mm),
        Maker::Hand { .. } => size.tine_distance_mm,
    };
    // The wall is thicker at its foot than the beam it is looked for with, the more the taller
    // it is, so the trunks count as that much thicker.
    let tall = line.iter().map(|at| at.z).fold(0.0, f32::max);
    let thicker_mm = (foot::thickness_mm(size, tall) - size.trunk_mm) / 2.0;
    let mut beside = busy.clone();
    for stick in &mut beside.sticks {
        stick.radius_mm += thicker_mm;
    }
    let mut pieces = Vec::new();
    for stretch in stretches(line, size, shortest_mm, &beside, placed) {
        let found = contact::stations(&stretch.points, size, placed);
        let at = contact::along(&stretch.points);
        // Where along the stretch the wall before ends.
        let mut end = f32::NEG_INFINITY;
        let mut from = 0;
        for run in found.split(Option::is_none) {
            let first = from;
            from += run.len() + 1;
            // A station without a height still leaves an opening of the full width.
            let near = at[first..first + run.len()]
                .partition_point(|&gone| gone - end < CHANNEL_MM - 1e-3);
            let run = &run[near..];
            if run.len() < 2 || at[first + near + run.len() - 1] - at[first + near] < shortest_mm {
                continue;
            }
            end = at[first + near + run.len() - 1];
            let stations: Vec<Station> = run.iter().copied().flatten().collect();
            let stations =
                foot::clear_of(&stations, &pieces, foot::thickness_mm(size, tall)).to_vec();
            if stations.len() < 2 {
                continue;
            }
            let parts = if size.tines {
                let tines = tines::place(&stations, size, apart_mm, placed);
                held_parts(&stations, &tines, size, apart_mm)
            } else {
                vec![(stations, Vec::new())]
            };
            for (stations, tines) in parts {
                let tops: Vec<Vec3> = stations.iter().map(|station| station.top).collect();
                if contact::along(&tops)
                    .last()
                    .is_some_and(|&long| long >= shortest_mm - 1e-3)
                {
                    pieces.push(Piece {
                        stations,
                        tines,
                        foot_mm: size.trunk_mm,
                    });
                }
            }
        }
    }
    (!pieces.is_empty()).then(|| Fin {
        ends,
        maker,
        group,
        missing_mm: missing_mm(line, &pieces),
        pieces,
    })
}

/// The parts of a wall with `stations` that its `tines`, in their order along it, hold: each from
/// under the whole of the first to under the whole of the last of a run of tines no more than twice
/// `apart_mm` from one another, or as far as leaves an opening between two parts. Wall that no
/// tine holds the model with would only keep the trees from it.
fn held_parts(
    stations: &[Station],
    tines: &[Vec3],
    size: &SupportType,
    apart_mm: f32,
) -> Vec<(Vec<Station>, Vec<Vec3>)> {
    let tops: Vec<Vec3> = stations.iter().map(|station| station.top).collect();
    let at = contact::along(&tops);
    let far = |tine: Vec3| contact::position_along(&tops, tine.truncate());
    // A part reaches past its outer tine by the radius of the tine at its bottom, which grows with
    // the gap, and by up to a station's step. Two parts are more than `CHANNEL_MM + 2` mm apart
    // from tine to tine, so the opening between them is that less what both reach.
    let together_mm = (2.0 * apart_mm).max(CHANNEL_MM + 2.0);
    let wide = |tine: Vec3| tines::widest_mm(stations, size, tine);
    tines
        .chunk_by(|&one, &two| far(two) - far(one) <= together_mm)
        .filter_map(|run| {
            let (&first, &last) = (run.first()?, run.last()?);
            let (first, last) = (far(first) - wide(first), far(last) + wide(last));
            let from = at.partition_point(|&gone| gone <= first + 1e-3).max(1) - 1;
            let to = at
                .partition_point(|&gone| gone < last - 1e-3)
                .min(at.len() - 1);
            Some((stations[from..=to].to_vec(), run.to_vec()))
        })
        .collect()
}

/// How much of `line`, seen from above, has no wall of `pieces`, which are in its order, beyond
/// an opening of [`CHANNEL_MM`] between two of them.
fn missing_mm(line: &[Vec3], pieces: &[Piece]) -> f32 {
    let long = contact::along(line).last().copied().unwrap_or(0.0);
    let closed = line.len() > 2 && line[0].distance(line[line.len() - 1]) <= ways::CLOSED_MM;
    let mut spans: Vec<[f32; 2]> = pieces
        .iter()
        .filter_map(|piece| {
            let (first, last) = (piece.stations.first()?, piece.stations.last()?);
            Some([first, last].map(|end| contact::position_along(line, end.top.truncate())))
        })
        .collect();
    if closed {
        // A piece of a ring may run over the place where its line begins.
        spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
    }
    let beyond = |gap: f32| (gap - CHANNEL_MM).max(0.0);
    let between: f32 = spans
        .windows(2)
        .map(|pair| beyond(pair[1][0] - pair[0][1]))
        .sum();
    let (Some(first), Some(last)) = (spans.first(), spans.last()) else {
        return long;
    };
    let ends = if closed {
        let round = if last[1] < last[0] { 0.0 } else { long };
        beyond(first[0] + round - last[1])
    } else {
        first[0] + (long - last[1])
    };
    // Under a hundredth of a millimetre is rounding.
    let missing = between + ends;
    if missing < 0.01 { 0.0 } else { missing }
}

/// Gives each piece of `fins` the thickness at the foot that its height asks for by the rule of
/// the trunks, and thins the walls of two fins that leave less than [`CHANNEL_MM`] between them,
/// never under the trunk's width. `groups` are those the fins' numbers name.
pub fn settle_feet(fins: &mut [Fin], groups: &[Group]) {
    foot::settle(fins, groups);
}

/// The shells of `fin` in plate coordinates: the wall of each piece, its tines and, without a
/// raft, the strip it stands on. Each is closed; they overlap.
pub(crate) fn shells(fin: &Fin, group: &Group, base: &Base) -> Mesh {
    let profile = SupportProfile::of(group, base);
    let mut mesh = raised(fin, group, base);
    if profile.raft == Raft::None {
        for piece in &fin.pieces {
            foot::strip(&mut mesh, piece, &profile.size);
        }
    }
    mesh
}

/// The [shells] of `fin` without the strips: what rises from the plate or the raft.
fn raised(fin: &Fin, group: &Group, base: &Base) -> Mesh {
    let profile = SupportProfile::of(group, base);
    let size = &profile.size;
    let mut mesh = Mesh::default();
    for piece in &fin.pieces {
        wall::wall(&mut mesh, piece, size, profile.wall_bottom_mm());
        for &tine in &piece.tines {
            tines::cone(&mut mesh, &piece.stations, size, tine);
        }
    }
    mesh
}

/// The walls of `fin` at its foot, seen from above.
pub(crate) fn footprint(fin: &Fin) -> Vec<Wall> {
    fin.pieces.iter().flat_map(foot::walls).collect()
}

/// Where `fin` holds the model, on its surface: the tines of each piece, or without them the place
/// over each station, midway between the surface over the two sides of its edge.
pub fn contacts(fin: &Fin) -> impl Iterator<Item = Vec3> + '_ {
    fin.pieces.iter().flat_map(|piece| {
        let edge = piece.tines.is_empty().then_some(&piece.stations);
        let joined = edge
            .into_iter()
            .flatten()
            .map(|station| station.sides[0].midpoint(station.sides[1]));
        piece.tines.iter().copied().chain(joined)
    })
}
