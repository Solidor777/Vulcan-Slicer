// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The tubes a tree is drawn as, each tip held to the wall behind it and laid on the face it
//! holds, and whether they keep out of the model.

use glam::Vec3;

use super::foot::trunk_bottom;
use super::head::ground_normal;
use super::tube::{RING_EPSILON_MM, Ring, Tube, along_to_level_mm};
use super::{Style, drawn, radius_at, strut, trunk};
use crate::clear::{Beam, clear};
use crate::column::{SURFACE_EPSILON_MM, face_normal, seat_mm};
use crate::placed::Placed;
use crate::profile::{Profiles, SupportProfile};
use crate::tree::SupportTree;

/// One straight run of a support as it is drawn, with the outward normal of the face each end is
/// built to meet: the tip at its top, the part it stands on at its bottom.
pub(super) struct Body {
    pub(super) tube: Tube,
    meets_top: Option<Vec3>,
    /// How far that face rises under the rim of the tip towards the tube, mm.
    seat_mm: f32,
    /// The point whose tip the tube carries from its contact, for a tube that starts at one.
    point: Option<usize>,
    /// The face's normal and how far down the axis it is met, mm: the tube itself runs on past
    /// it by its bite.
    meets_bottom: Option<(Vec3, f32)>,
}

/// Every strut of `tree` and the trunk under it, as the mesher draws them and as [`sound`] tests
/// them; the foot is the pad's, tested where it is placed.
pub(super) fn bodies(tree: &SupportTree, profiles: Profiles<'_>, placed: &Placed<'_>) -> Vec<Body> {
    let profile = profiles.of(tree.group());
    let tree = &*drawn(tree, profile);
    let style = Style::of(tree, profile);
    let nodes = tree.nodes();
    let mut bodies: Vec<Body> = tree
        .struts()
        .map(|(child, parent)| {
            let leaf = nodes[child].is_leaf();
            let (style, own) = if leaf {
                let into = nodes[child].position - nodes[parent].position;
                let style = style.at_tip(placed, nodes[child].position, into);
                (style, profiles.of(tree.head_group(child)))
            } else {
                (style, profile)
            };
            let tube = strut(tree, child, parent, own, style);
            Body {
                meets_top: leaf.then(|| style.face.unwrap_or(tube.direction)),
                seat_mm: style
                    .face
                    .filter(|_| leaf)
                    .map_or(0.0, |face| seat(placed, &tube, face)),
                point: nodes[child].point.filter(|_| leaf),
                meets_bottom: None,
                tube,
            }
        })
        .collect();
    bodies.push(trunk_body(tree, profile, style, placed));
    bodies
}

/// The trunk of `tree` as a body. A tree of one node has its tip on the trunk itself.
fn trunk_body(
    tree: &SupportTree,
    profile: &SupportProfile,
    style: Style,
    placed: &Placed<'_>,
) -> Body {
    let (root, landing) = (tree.root(), tree.landing());
    let style = if root.is_leaf() {
        style.at_tip(
            placed,
            root.position,
            root.position - trunk_bottom(tree, profile),
        )
    } else {
        style
    };
    let tube = trunk(tree, profile, style);
    Body {
        meets_top: root.is_leaf().then(|| style.face.unwrap_or(tube.direction)),
        seat_mm: style
            .face
            .filter(|_| root.is_leaf())
            .map_or(0.0, |face| seat(placed, &tube, face)),
        point: root.point.filter(|_| root.is_leaf()),
        meets_bottom: (landing.on_model && !landing.on_support).then(|| {
            let ground = ground_normal(placed, landing).unwrap_or(-tube.direction);
            (ground, (landing.base - tube.top).dot(tube.direction))
        }),
        tube,
    }
}

/// How far the face with outward normal `face` rises under the rim of the tip `tube` starts with.
fn seat(placed: &Placed<'_>, tube: &Tube, face: Vec3) -> f32 {
    seat_mm(placed, tube.top, face, radius_at(&tube.rings, 0.0)).unwrap_or(0.0)
}

impl Style {
    /// This style at a tip touching the model at `contact`, coming in along `into`: held
    /// to half the wall behind it, and laid on the face it holds.
    fn at_tip(self, placed: &Placed<'_>, contact: Vec3, into: Vec3) -> Self {
        Self {
            bite_limit_mm: wall_mm(placed, contact, into) * WALL_BITTEN,
            face: face_normal(placed, contact),
            ..self
        }
    }
}

/// How much of the wall behind a contact a tip may bite into: half, so that what is left
/// over it still holds and nothing of the tip shows on the far side.
const WALL_BITTEN: f32 = 0.5;

/// How thick the model is behind `contact`, going `into` it, mm: to where a ray leaves it, or
/// unbounded; a contact a hair off the face is measured from the face it meets first.
fn wall_mm(placed: &Placed<'_>, contact: Vec3, into: Vec3) -> f32 {
    let Some(direction) = into.try_normalize() else {
        return f32::INFINITY;
    };
    let mut from = contact + direction * SURFACE_EPSILON_MM;
    let mut entered_mm = SURFACE_EPSILON_MM;
    for _ in 0..2 {
        let Some(hit) = placed.raycast(from, direction) else {
            return f32::INFINITY;
        };
        if hit.normal.dot(direction) > 0.0 {
            return entered_mm + hit.distance;
        }
        from = hit.point + direction * SURFACE_EPSILON_MM;
        entered_mm = SURFACE_EPSILON_MM;
    }
    f32::INFINITY
}

/// How far a body may graze the model and still be sound, millimetres: a layer of the
/// finest printer, under which a facet of the model and a facet of the body only touch.
const GRAZE_MM: f32 = 0.05;

/// The least air a small pillar keeps from the model, mm: cured
/// resin spreads less than this, so it does not grow onto the wall beside it.
pub(crate) const LEAST_AIR_MM: f32 = 0.2;

/// Whether every body of `tree`, as it is drawn, keeps out of the model past the ends
/// built to meet it: the one test a finished support is held to.
pub(crate) fn sound(tree: &SupportTree, profiles: Profiles<'_>, placed: &Placed<'_>) -> bool {
    bodies(tree, profiles, placed)
        .iter()
        .all(|body| body_clear(placed, body, -GRAZE_MM))
}

/// Whether every body of `tree` also keeps [`LEAST_AIR_MM`] past the ends built to meet the model.
pub(crate) fn airy(tree: &SupportTree, profiles: Profiles<'_>, placed: &Placed<'_>) -> bool {
    bodies(tree, profiles, placed)
        .iter()
        .all(|body| body_clear(placed, body, LEAST_AIR_MM))
}

/// What of a tree fails [`sound`].
#[derive(Debug, PartialEq)]
pub(crate) enum Fault {
    /// Only the tubes of these points, from their contacts to where they join.
    Heads(Vec<usize>),
    /// A strut between joints, or the trunk.
    Trunk,
}

/// What of `tree` fails [`sound`], or `None` when nothing does.
pub(crate) fn faults(
    tree: &SupportTree,
    profiles: Profiles<'_>,
    placed: &Placed<'_>,
) -> Option<Fault> {
    let mut heads = Vec::new();
    for body in bodies(tree, profiles, placed) {
        if body_clear(placed, &body, -GRAZE_MM) {
            continue;
        }
        match body.point {
            Some(point) => heads.push(point),
            None => return Some(Fault::Trunk),
        }
    }
    (!heads.is_empty()).then_some(Fault::Heads(heads))
}

/// Whether `body`, widened by `air_mm`, meets the model only where an end of it is built to.
fn body_clear(placed: &Placed<'_>, body: &Body, air_mm: f32) -> bool {
    let rings = &body.tube.rings;
    let (Some(first), Some(last)) = (rings.first(), rings.last()) else {
        return true;
    };
    let start = first.along_mm.max(0.0);
    // Only to where the axis meets the level its end is folded onto: past it, all is under
    // that level, in the pad, the raft or the plate.
    let drawn_mm = body.tube.floor_z.map_or(last.along_mm, |floor_z| {
        along_to_level_mm(body.tube.top, body.tube.direction, floor_z).min(last.along_mm)
    });
    let end = body
        .meets_bottom
        .map_or(drawn_mm, |(_, face_mm)| face_mm.min(drawn_mm));
    let from_mm = match body.meets_top {
        Some(face) => match leaves(
            rings,
            body.tube.direction,
            face,
            (start, end),
            (air_mm, body.seat_mm),
        ) {
            Some(along) => along,
            None => return false,
        },
        None => start,
    };
    let to_mm = match body.meets_bottom {
        Some((face, _)) => match leaves(
            rings,
            -body.tube.direction,
            face,
            (end, start),
            (air_mm, 0.0),
        ) {
            Some(along) => along,
            None => return false,
        },
        None => end,
    };
    let at = |along: f32| body.tube.top + body.tube.direction * along;
    let mut marks: Vec<f32> = rings
        .iter()
        .map(|ring| ring.along_mm)
        .filter(|along| *along > from_mm && *along < to_mm)
        .collect();
    marks.insert(0, from_mm);
    marks.push(to_mm);
    marks.windows(2).all(|pair| {
        let beam = Beam {
            from: at(pair[0]),
            to: at(pair[1]),
            from_radius_mm: (radius_at(rings, pair[0]) + air_mm).max(0.0),
            to_radius_mm: (radius_at(rings, pair[1]) + air_mm).max(0.0),
        };
        pair[1] - pair[0] < RING_EPSILON_MM || clear(placed, &beam)
    })
}

/// How far along the axis, `from_mm` towards `to_mm`, a body leaving the face with outward normal
/// `face` towards `away`, widened by `air_mm`, stands a graze off its plane raised by `seat_mm`.
fn leaves(
    rings: &[Ring],
    away: Vec3,
    face: Vec3,
    (from_mm, to_mm): (f32, f32),
    (air_mm, seat_mm): (f32, f32),
) -> Option<f32> {
    let off = away.dot(face);
    if off <= 0.0 {
        return None;
    }
    let slant = (1.0 - off * off).max(0.0).sqrt();
    let span = (to_mm - from_mm).abs();
    let toward = (to_mm - from_mm).signum();
    let mut gone = 0.0;
    while gone <= span {
        let along = toward.mul_add(gone, from_mm);
        let radius_mm = (radius_at(rings, along) + air_mm).max(0.0);
        if gone * off >= radius_mm.mul_add(slant, GRAZE_MM + seat_mm) {
            return Some(along);
        }
        gone += LEAVING_STEP_MM;
    }
    None
}

/// How finely [`leaves`] walks down a body for where it stands off its face, millimetres.
const LEAVING_STEP_MM: f32 = 0.02;
