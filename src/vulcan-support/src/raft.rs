// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The slab under the feet and the walls.

use glam::{Vec2, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::hull::flat_hull;
use vulcan_task::{Cancelled, TaskContext};

use crate::base::SAME_PLACE_MM;
use crate::fins::Wall;
use crate::mesher::footing_radius_mm;
use crate::placed::Placed;
use crate::profile::Profiles;
use crate::set::{Base, Raft};
use crate::tree::SupportTree;

/// Model corners one worker takes the hull of before the hulls of the chunks are merged.
const HULL_CHUNK: usize = 16_384;

/// The most one segment of a rounded corner turns through, radians: fifteen degrees.
const ARC_STEP_RAD: f32 = std::f32::consts::PI / 12.0;

/// Sides of the polygon a round foot is drawn as.
const FOOT_SIDES: usize = 16;

/// How far the top of the raft reaches past the feet and the model, at the least, mm.
const MARGIN_MM: f32 = 2.0;

/// How far the wall of the raft leans in from the vertical going down, degrees.
const WALL_DEG: f32 = 30.0;

/// How much narrower a raft of `thickness_mm` is at the plate than at its top, on each side, mm.
fn lean_in_mm(thickness_mm: f32) -> f32 {
    thickness_mm * WALL_DEG.to_radians().tan()
}

/// How far the top of a raft of `thickness_mm` reaches past what stands on it, mm: enough for the
/// raft to be under all of it at the plate too.
fn margin_mm(thickness_mm: f32) -> f32 {
    MARGIN_MM.max(lean_in_mm(thickness_mm))
}

/// Where a support meets the raft, and how wide.
#[derive(Debug, Clone, Copy)]
struct Foot {
    centre: Vec2,
    radius_mm: f32,
}

/// The corners of `strip` seen from above, counter-clockwise.
fn corners(strip: Wall) -> [Vec2; 4] {
    let side = (strip.to - strip.from).normalize_or_zero().perp() * strip.half_mm;
    [
        strip.from - side,
        strip.to - side,
        strip.to + side,
        strip.from + side,
    ]
}

/// The raft under every support that reaches the plate and under every wall standing on one of
/// `strips`, or `None` when `base` asks for none or nothing reaches the plate. Trunks and walls
/// pass into it by the overlap rule. `profiles` is `None` for a set with no tree.
pub(crate) fn raft(
    trees: &[SupportTree],
    strips: &[Wall],
    placed: &Placed<'_>,
    profiles: Option<Profiles<'_>>,
    base: &Base,
    task: &TaskContext,
) -> Result<Option<Mesh>, Cancelled> {
    let feet: Vec<Foot> = profiles.map_or_else(Vec::new, |profiles| {
        trees
            .iter()
            .filter(|tree| !tree.landing().on_model)
            .map(|tree| Foot {
                centre: tree.landing().base.truncate(),
                radius_mm: footing_radius_mm(tree, profiles.of(tree.group())),
            })
            .collect()
    });
    if feet.is_empty() && strips.is_empty() {
        return Ok(None);
    }
    let mut mesh = Mesh::default();
    match base.raft() {
        Raft::None => return Ok(None),
        Raft::Plate { thickness_mm } => {
            let mut points = footprint(placed, task)?;
            for foot in &feet {
                points.extend(circle(foot.centre, foot.radius_mm));
            }
            points.extend(strips.iter().flat_map(|&strip| corners(strip)));
            let outline = rounded(&flat_hull(&points), margin_mm(thickness_mm));
            slab(&mut mesh, &outline, thickness_mm);
        }
        Raft::Strips { thickness_mm } => {
            connected(&mut mesh, &feet, strips, thickness_mm, task)?;
        }
    }
    Ok(Some(mesh))
}

/// The corners of the convex hull of each run of the model's corners, seen from above.
fn footprint(placed: &Placed<'_>, task: &TaskContext) -> Result<Vec<Vec2>, Cancelled> {
    let mut points = Vec::new();
    for (mesh, placement) in placed.meshes() {
        let hulls = task.map_chunks(&mesh.vertices, HULL_CHUNK, |_, vertices| {
            let flat: Vec<Vec2> = vertices
                .iter()
                .map(|vertex| {
                    let at = placement.transform_point3(vertex.as_dvec3());
                    at.as_vec3().truncate()
                })
                .collect();
            flat_hull(&flat)
        })?;
        points.extend(hulls.into_iter().flatten());
    }
    Ok(points)
}

/// The outward normal of the edge `from`..`to` of a counter-clockwise polygon.
fn normal(from: Vec2, to: Vec2) -> Vec2 {
    -(to - from).normalize_or_zero().perp()
}

/// `outline` pushed `margin_mm` out with every corner rounded: its Minkowski sum with a
/// disc.
fn rounded(outline: &[Vec2], margin_mm: f32) -> Vec<Vec2> {
    let count = outline.len();
    if margin_mm <= SAME_PLACE_MM || count < 3 {
        return outline.to_vec();
    }
    let mut out = Vec::new();
    for index in 0..count {
        let here = outline[index];
        let before = normal(outline[(index + count - 1) % count], here);
        let after = normal(here, outline[(index + 1) % count]);
        let turn = before.perp_dot(after).atan2(before.dot(after));
        if turn <= SAME_PLACE_MM {
            out.push(here + before * margin_mm);
        } else {
            arc(&mut out, here, before, turn, margin_mm);
        }
    }
    out
}

/// The points of an arc of `radius_mm` about `centre`, from direction `start` turning
/// `turn_rad` counter-clockwise, both ends included.
fn arc(out: &mut Vec<Vec2>, centre: Vec2, start: Vec2, turn_rad: f32, radius_mm: f32) {
    let steps = (turn_rad / ARC_STEP_RAD).ceil().max(1.0) as usize;
    for step in 0..=steps {
        let angle = turn_rad * step as f32 / steps as f32;
        out.push(centre + Vec2::from_angle(angle).rotate(start) * radius_mm);
    }
}

/// Every side of a convex `outline` moved `distance_mm` out, or in when negative, its
/// corners kept sharp. The vertex count does not change.
fn mitred(outline: &[Vec2], distance_mm: f32) -> Vec<Vec2> {
    let count = outline.len();
    (0..count)
        .map(|index| {
            let here = outline[index];
            let before = normal(outline[(index + count - 1) % count], here);
            let after = normal(here, outline[(index + 1) % count]);
            let scale = 1.0 + before.dot(after);
            if scale < SAME_PLACE_MM {
                here
            } else {
                here + (before + after) * (distance_mm / scale)
            }
        })
        .collect()
}

fn circle(centre: Vec2, radius_mm: f32) -> Vec<Vec2> {
    (0..FOOT_SIDES)
        .map(|side| {
            let angle = std::f32::consts::TAU * side as f32 / FOOT_SIDES as f32;
            centre + Vec2::from_angle(angle) * radius_mm
        })
        .collect()
}

/// A closed slab with `outline`, counter-clockwise, as its top at `thickness_mm`. Its walls lean in
/// towards the plate, so that a scraper gets under the edge to lift the print off.
fn slab(mesh: &mut Mesh, outline: &[Vec2], thickness_mm: f32) {
    let count = outline.len();
    let middle = outline.iter().fold(Vec2::ZERO, |sum, &p| sum + p) / count as f32;
    let inset_mm = lean_in_mm(thickness_mm);

    let first = mesh.vertices.len() as u32;
    for point in mitred(outline, -inset_mm) {
        mesh.vertices.push(point.extend(0.0));
    }
    for point in outline {
        mesh.vertices.push(point.extend(thickness_mm));
    }
    let low_middle = mesh.vertices.len() as u32;
    mesh.vertices.push(middle.extend(0.0));
    let high_middle = low_middle + 1;
    mesh.vertices
        .push(Vec3::new(middle.x, middle.y, thickness_mm));

    let low = |index: usize| first + (index % count) as u32;
    let high = |index: usize| first + (count + index % count) as u32;
    for index in 0..count {
        mesh.faces.push([low_middle, low(index + 1), low(index)]);
        mesh.faces.push([high_middle, high(index), high(index + 1)]);
        mesh.faces
            .push([low(index), low(index + 1), high(index + 1)]);
        mesh.faces.push([low(index), high(index + 1), high(index)]);
    }
}

/// A pad under every foot and wall and strips along the shortest network that joins them all, each
/// as wide at the plate as the smaller of its two feet. A wall takes part in the network with both
/// its ends, joined already by its pad, each as a foot as wide as the wall's strip.
fn connected(
    mesh: &mut Mesh,
    feet: &[Foot],
    walls: &[Wall],
    thickness_mm: f32,
    task: &TaskContext,
) -> Result<(), Cancelled> {
    for foot in feet {
        slab(
            mesh,
            &circle(foot.centre, foot.radius_mm + margin_mm(thickness_mm)),
            thickness_mm,
        );
    }
    for wall in walls {
        let outline = rounded(&corners(*wall), margin_mm(thickness_mm));
        slab(mesh, &outline, thickness_mm);
    }
    let ends = walls.iter().flat_map(|wall| {
        [wall.from, wall.to].map(|centre| Foot {
            centre,
            radius_mm: wall.half_mm,
        })
    });
    let joints: Vec<Foot> = feet.iter().copied().chain(ends).collect();
    let centres: Vec<Vec2> = joints.iter().map(|joint| joint.centre).collect();
    for (one, two) in spanning_tree(&centres, feet.len(), task)? {
        let (from, to) = (centres[one], centres[two]);
        // Two feet in one place, or two ends of one wall, need no strip: their pads are one.
        if from.distance(to) < SAME_PLACE_MM || same_wall(one, two, feet.len()) {
            continue;
        }
        let radius = joints[one].radius_mm.min(joints[two].radius_mm);
        let half_width = radius + lean_in_mm(thickness_mm);
        let along = (to - from).normalize_or_zero();
        // The ends lean in too: at the plate the strip still runs from foot to foot.
        let strip = Wall {
            from: from - along * lean_in_mm(thickness_mm),
            to: to + along * lean_in_mm(thickness_mm),
            half_mm: half_width,
        };
        slab(mesh, &corners(strip), thickness_mm);
    }
    Ok(())
}

/// Whether points `one` and `two` are the two ends of one wall, where the points from `ends_from`
/// on are the ends of the walls, two by two.
fn same_wall(one: usize, two: usize, ends_from: usize) -> bool {
    one >= ends_from && two >= ends_from && (one - ends_from) / 2 == (two - ends_from) / 2
}

/// The edges of the Euclidean minimum spanning tree of `points`, by Prim's algorithm on
/// the complete graph ("Shortest connection networks and some generalizations", 1957). Quadratic in
/// the joints, one for each foot and two for each straight part of a wall, not in the faces. The two ends of one wall, as [`same_wall`]
/// has them, count as no distance apart.
fn spanning_tree(
    points: &[Vec2],
    ends_from: usize,
    task: &TaskContext,
) -> Result<Vec<(usize, usize)>, Cancelled> {
    let count = points.len();
    let mut joined = vec![false; count];
    let mut nearest: Vec<(f32, usize)> = vec![(f32::INFINITY, 0); count];
    let mut edges = Vec::with_capacity(count.saturating_sub(1));
    let mut latest = 0;
    for _ in 1..count {
        task.check()?;
        joined[latest] = true;
        let mut best: Option<usize> = None;
        for index in 0..count {
            if joined[index] {
                continue;
            }
            let distance = if same_wall(index, latest, ends_from) {
                0.0
            } else {
                (points[index] - points[latest]).length_squared()
            };
            if distance < nearest[index].0 {
                nearest[index] = (distance, latest);
            }
            if best.is_none_or(|other| nearest[index].0 < nearest[other].0) {
                best = Some(index);
            }
        }
        let Some(next) = best else { break };
        edges.push((nearest[next].1, next));
        latest = next;
    }
    Ok(edges)
}

#[cfg(test)]
mod tests;
