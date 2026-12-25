// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Straight runs of a support as circles along an axis, swept into closed shells.

use glam::{Quat, Vec3};
use vulcan_geom::Mesh;

/// Rings closer together than this are the same ring, and the band between them would be
/// a strip of zero-area faces. Well under the pitch of any printable panel.
pub(super) const RING_EPSILON_MM: f32 = 1e-4;

/// One circle of a tube: where along the tube it sits, and how wide it is there.
#[derive(Debug, Clone, Copy)]
pub(super) struct Ring {
    /// Distance from the top of the tube along its axis, millimetres. Negative above it,
    /// which is where a sphere tip reaches.
    pub(super) along_mm: f32,
    pub(super) radius_mm: f32,
}

/// How many rings a rounded end is drawn with, the tube's own last ring among them. At a
/// bend the outside of the joint is these ends, so they are drawn round.
pub(super) const DOME_RINGS: u32 = 6;

/// A straight run of a support: an axis, the circles along it and what closes its top.
pub(super) struct Tube {
    pub(super) top: Vec3,
    pub(super) direction: Vec3,
    pub(super) rings: Vec<Ring>,
    /// Sides the ring polygon is drawn with.
    pub(super) sides: usize,
    /// What closes the top: the middle of the tip for a tube that starts at a contact, the
    /// pole of its dome for one that starts at a joint.
    pub(super) apex: Option<Vec3>,
    /// The pole of a rounded bottom, for a tube that ends at a joint.
    pub(super) tail: Option<Vec3>,
    /// Height of the level its lower end is cut on, mm: the top of its foot or raft less the
    /// bite, or the plate.
    pub(super) floor_z: Option<f32>,
}

/// A tube with nothing in it, for a strut of no length.
pub(super) fn empty_tube(top: Vec3) -> Tube {
    Tube {
        top,
        direction: -Vec3::Z,
        rings: Vec::new(),
        sides: 3,
        apex: None,
        tail: None,
        floor_z: None,
    }
}

/// How far past where its axis meets a level a tube running `direction` runs on for all of its
/// last ring of `radius_mm` to be under that level, mm.
pub(super) fn under_level_mm(direction: Vec3, radius_mm: f32) -> f32 {
    radius_mm * direction.truncate().length() / descent(direction)
}

/// How far along a tube from `top` running `direction` its axis meets the level `floor_z`, mm.
pub(super) fn along_to_level_mm(top: Vec3, direction: Vec3, floor_z: f32) -> f32 {
    (top.z - floor_z) / descent(direction)
}

/// How much height a tube running `direction` loses per mm along it, kept off zero.
pub(super) fn descent(direction: Vec3) -> f32 {
    (-direction.z).max(f32::EPSILON)
}

/// The rings of a dome a tube of `radius_mm` starts under, down to its full width at the
/// top of the tube. The pole, `radius_mm` back along the axis, is the tube's apex.
pub(super) fn dome(rings: &mut Vec<Ring>, radius_mm: f32) {
    for step in 1..=DOME_RINGS {
        let angle = std::f32::consts::FRAC_PI_2 * step as f32 / DOME_RINGS as f32;
        push(rings, -radius_mm * angle.cos(), radius_mm * angle.sin());
    }
}

/// The rings that round a tube of `radius_mm` off below `along_mm`, where its body ends.
/// The pole, `radius_mm` further along the axis, is the tube's tail.
pub(super) fn round_off(rings: &mut Vec<Ring>, along_mm: f32, radius_mm: f32) {
    for step in 0..DOME_RINGS {
        let angle = std::f32::consts::FRAC_PI_2 * step as f32 / DOME_RINGS as f32;
        push(
            rings,
            radius_mm.mul_add(angle.sin(), along_mm),
            radius_mm * angle.cos(),
        );
    }
}

/// Adds a ring, never above the one before it and never twice in the same place.
pub(super) fn push(rings: &mut Vec<Ring>, along_mm: f32, radius_mm: f32) {
    let along_mm = rings
        .last()
        .map_or(along_mm, |last: &Ring| along_mm.max(last.along_mm));
    let same = rings.last().is_some_and(|last: &Ring| {
        (last.along_mm - along_mm).abs() < RING_EPSILON_MM
            && (last.radius_mm - radius_mm).abs() < RING_EPSILON_MM
    });
    if !same {
        rings.push(Ring {
            along_mm,
            radius_mm,
        });
    }
}

/// The two unit vectors a tube's circles are drawn in: the plate's own axes turned the least
/// way from straight down, so tubes meeting at a shallow angle line their facets up.
pub(super) fn frame(direction: Vec3) -> (Vec3, Vec3) {
    let turn = Quat::from_rotation_arc(-Vec3::Z, direction);
    (turn * Vec3::X, turn * Vec3::Y)
}

/// Turns one tube into a closed solid: a cap on top, a band between each pair of rings,
/// and a flat disc or a rounded end underneath. Every edge ends up in exactly two faces.
pub(super) fn sweep(mesh: &mut Mesh, tube: &Tube) {
    let Some(&bottom) = tube.rings.last() else {
        return;
    };
    if tube.rings.len() < 2 && tube.apex.is_none() {
        return;
    }

    let facets = tube.sides;
    let (across, up) = frame(tube.direction);
    let first = mesh.vertices.len() as u32;

    mesh.vertices.push(
        tube.apex
            .unwrap_or(tube.top + tube.direction * tube.rings[0].along_mm),
    );
    let last = tube.rings.len() - 1;
    for ring in &tube.rings {
        let center = tube.top + tube.direction * ring.along_mm;
        for facet in 0..facets {
            let angle = std::f32::consts::TAU * facet as f32 / facets as f32;
            let offset = (across * angle.cos() + up * angle.sin()) * ring.radius_mm;
            mesh.vertices.push(center + offset);
        }
    }
    let bottom_center = mesh.vertices.len() as u32;
    mesh.vertices.push(
        tube.tail
            .unwrap_or(tube.top + tube.direction * bottom.along_mm),
    );

    let cap = first;
    let ring_at = |index: usize, facet: usize| -> u32 {
        first + 1 + (index * facets + facet % facets) as u32
    };
    for facet in 0..facets {
        mesh.faces
            .push([cap, ring_at(0, facet), ring_at(0, facet + 1)]);
    }

    for upper in 0..tube.rings.len().saturating_sub(1) {
        let lower = upper + 1;
        for facet in 0..facets {
            mesh.faces.push([
                ring_at(upper, facet),
                ring_at(lower, facet),
                ring_at(upper, facet + 1),
            ]);
            mesh.faces.push([
                ring_at(upper, facet + 1),
                ring_at(lower, facet),
                ring_at(lower, facet + 1),
            ]);
        }
    }

    for facet in 0..facets {
        mesh.faces.push([
            bottom_center,
            ring_at(last, facet + 1),
            ring_at(last, facet),
        ]);
    }
    cut_level(&mut mesh.vertices[first as usize..], tube);
}

/// Lays `tube`'s end, drawn as `vertices`, in its `floor_z`: each vertex under it slides back
/// up the axis, staying on the wall, so the end is the wall's own section there.
fn cut_level(vertices: &mut [Vec3], tube: &Tube) {
    let Some(floor_z) = tube.floor_z else {
        return;
    };
    let down = descent(tube.direction);
    if down <= f32::EPSILON {
        return;
    }
    for vertex in vertices.iter_mut().filter(|vertex| vertex.z < floor_z) {
        *vertex -= tube.direction * ((floor_z - vertex.z) / down);
    }
}
